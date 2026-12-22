//! Steps two and three: the Xbox Live user token, then the XSTS token for Minecraft.

use reqwest::Url;
use reqwest::header::{HeaderMap, HeaderValue};
use serde::Deserialize;
use serde_json::{Value, json};

use super::http::{Reply, Services, url};
use super::{Error, Kind, Secret, XboxRefusal};

/// Both steps' answer. `user_hash` names the account, so it stays out of errors too.
pub(super) struct XboxToken {
    pub token: Secret,
    pub user_hash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct TokenReply {
    token: Secret,
    display_claims: Claims,
}

#[derive(Deserialize)]
struct Claims {
    xui: Vec<Claim>,
}

#[derive(Deserialize)]
struct Claim {
    uhs: Option<String>,
}

#[derive(Deserialize)]
struct RefusalReply {
    #[serde(rename = "XErr")]
    code: u64,
}

impl Services<'_> {
    pub async fn xbox_token(&self, microsoft: &Secret) -> Result<XboxToken, Error> {
        let address = url(&self.config.endpoints.xbox_user, "user/authenticate")?;
        let body = json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={}", microsoft.expose()),
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
        });
        self.ask_xbox("the Xbox user token", address, &body).await
    }

    pub async fn xsts_token(&self, xbox: &XboxToken) -> Result<XboxToken, Error> {
        let call = "the XSTS token";
        let address = url(&self.config.endpoints.xsts, "xsts/authorize")?;
        let body = json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbox.token.expose()] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT",
        });
        let xsts = self.ask_xbox(call, address, &body).await?;
        if xsts.user_hash != xbox.user_hash {
            let detail = format!("{call}: it is for another user than the Xbox one");
            return Err(Error::new(Kind::Protocol, detail));
        }
        Ok(xsts)
    }

    async fn ask_xbox(
        &self,
        call: &'static str,
        address: Url,
        body: &Value,
    ) -> Result<XboxToken, Error> {
        let mut headers = HeaderMap::new();
        headers.insert("x-xbl-contract-version", HeaderValue::from_static("1"));
        let reply = self.post_json(call, address, headers, body).await?;
        if !reply.status.is_success() {
            return Err(refusal(&reply));
        }
        let TokenReply {
            token,
            display_claims,
        } = reply.read()?;
        let user_hash = display_claims.xui.into_iter().find_map(|claim| claim.uhs);
        Ok(XboxToken {
            token,
            user_hash: user_hash.ok_or_else(|| reply.protocol("it names no user"))?,
        })
    }
}

/// The text of every refusal ends with its code, the ones with a name too: adults have been told
/// that they have a child's account, and only the code settles that.
fn refusal(reply: &Reply) -> Error {
    match reply.json() {
        Some(RefusalReply { code }) => {
            let refusal = XboxRefusal::from_code(code);
            let detail = format!("{}: refused, {refusal:?} (Xbox error {code})", reply.call);
            Error::new(Kind::Xbox { refusal, code }, detail)
        }
        None => reply.unexpected(),
    }
}
