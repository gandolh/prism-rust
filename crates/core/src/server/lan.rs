//! Where friends on the home network find a server on this computer. Nothing is sent to find out.

use std::io;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use super::model::DEFAULT_PORT;
use crate::error::{Error, ErrorKind};

/// An address for documentation, which nobody has. The way there is the way out of the home.
const FAR_AWAY: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
/// Parts of the names of adapters that lead to other systems inside this computer.
const VIRTUAL: [&str; 7] = [
    "vethernet",
    "docker",
    "br-",
    "veth",
    "virbr",
    "virtualbox",
    "vmware",
];

/// An address of one of this computer's network adapters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub name: String,
    pub address: Ipv4Addr,
    pub is_up: bool,
}

/// The addresses friends on the home network can use: the one of the adapter that leads out, or every
/// one that may be it. Empty without a home network. Blocks for a moment.
pub fn addresses() -> Result<Vec<Ipv4Addr>, Error> {
    let found = if_addrs::get_if_addrs().map_err(|err| {
        Error::new(ErrorKind::Other, "listing the network adapters").with_source(err)
    })?;
    let adapters: Vec<Adapter> = found
        .into_iter()
        .filter_map(|one| match one.ip() {
            IpAddr::V4(address) => Some(Adapter {
                is_up: one.is_oper_up(),
                name: one.name,
                address,
            }),
            IpAddr::V6(_) => None,
        })
        .collect();
    let way_out = way_out()
        .inspect_err(|err| tracing::info!("no network leads out: {err}"))
        .ok();
    Ok(home_addresses(&adapters, way_out))
}

/// Connecting a UDP socket sends nothing: it only asks the system which address it would send from.
fn way_out() -> io::Result<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect((FAR_AWAY, 9))?;
    match socket.local_addr()?.ip() {
        IpAddr::V4(address) => Ok(address),
        IpAddr::V6(_) => Err(io::ErrorKind::Unsupported.into()),
    }
}

fn home_addresses(adapters: &[Adapter], way_out: Option<Ipv4Addr>) -> Vec<Ipv4Addr> {
    let mut home = Vec::new();
    for Adapter { name, address, .. } in adapters.iter().filter(|adapter| adapter.is_up) {
        let name = name.to_lowercase();
        let is_virtual = VIRTUAL.iter().any(|part| name.contains(part));
        // Neither this computer's own 127.0.0.1 nor the 169.254 of an adapter without a network.
        if address.is_private() && !is_virtual && !home.contains(address) {
            home.push(*address);
        }
    }
    match way_out.filter(|address| home.contains(address)) {
        Some(address) => vec![address],
        None => home,
    }
}

/// What a friend types: the game adds the usual port by itself.
pub fn typed_address(address: Ipv4Addr, port: u16) -> String {
    if port == DEFAULT_PORT {
        address.to_string()
    } else {
        format!("{address}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(adapters: &[(&str, [u8; 4])], way_out: Option<[u8; 4]>) -> Vec<String> {
        let adapters: Vec<Adapter> = adapters
            .iter()
            .map(|(name, address)| Adapter {
                name: (*name).to_owned(),
                address: (*address).into(),
                is_up: true,
            })
            .collect();
        let found = home_addresses(&adapters, way_out.map(Ipv4Addr::from));
        found.iter().map(Ipv4Addr::to_string).collect()
    }

    #[test]
    fn adapters_inside_the_computer_and_without_a_network_are_left_out() {
        let adapters = [
            ("lo", [127, 0, 0, 1]),
            ("docker0", [172, 17, 0, 1]),
            ("br-5f2c91", [172, 18, 0, 1]),
            ("veth12ab", [10, 1, 0, 1]),
            ("virbr0", [192, 168, 122, 1]),
            ("vEthernet (WSL)", [172, 28, 0, 1]),
            ("VirtualBox Host-Only Network", [192, 168, 56, 1]),
            ("VMware Network Adapter VMnet8", [192, 168, 80, 1]),
            ("Ethernet 2", [169, 254, 10, 20]),
            ("tailscale0", [100, 100, 1, 2]),
            ("wwan0", [203, 0, 113, 5]),
            ("Wi-Fi", [192, 168, 1, 20]),
        ];
        assert_eq!(home(&adapters, None), ["192.168.1.20"]);
        // The way out of a computer whose network is a virtual one is no address for friends.
        assert_eq!(home(&adapters, Some([172, 28, 0, 1])), ["192.168.1.20"]);
        assert_eq!(home(&adapters[..11], None), [""; 0]);
    }

    #[test]
    fn of_two_real_adapters_the_one_that_leads_out_wins() {
        let two = [
            ("eth0", [10, 0, 0, 7]),
            ("wlan0", [172, 31, 255, 254]),
            // A second address from the same network says nothing new.
            ("wlan0", [172, 31, 255, 254]),
        ];
        assert_eq!(home(&two, Some([172, 31, 255, 254])), ["172.31.255.254"]);
        assert_eq!(home(&two, None), ["10.0.0.7", "172.31.255.254"]);
        let elsewhere = Some([100, 64, 0, 9]);
        assert_eq!(home(&two, elsewhere), ["10.0.0.7", "172.31.255.254"]);
    }

    #[test]
    fn an_adapter_that_is_down_is_left_out() {
        let address = Ipv4Addr::new(192, 168, 1, 20);
        let down = Adapter {
            name: "Wi-Fi".to_owned(),
            address,
            is_up: false,
        };
        assert_eq!(
            home_addresses(&[down], Some(address)),
            [Ipv4Addr::LOCALHOST; 0]
        );
    }

    #[test]
    fn a_friend_types_the_port_only_when_it_isnt_the_usual_one() {
        let address = Ipv4Addr::new(192, 168, 1, 20);
        assert_eq!(typed_address(address, 25565), "192.168.1.20");
        assert_eq!(typed_address(address, 25566), "192.168.1.20:25566");
    }
}
