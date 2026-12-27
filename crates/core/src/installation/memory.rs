//! How much memory this computer has, and how much of it the game gets when nobody chose.

use std::sync::OnceLock;

use sysinfo::{MemoryRefreshKind, RefreshKind, System};

const ENOUGH_MB: u32 = 4096;
/// Two thirds of this is [`ENOUGH_MB`].
const SMALL_COMPUTER_MB: u32 = 6144;
const MB: u64 = 1024 * 1024;

/// All of this computer's memory. Asked once; the first call blocks.
pub fn total_memory_mb() -> u32 {
    static TOTAL: OnceLock<u32> = OnceLock::new();
    *TOTAL.get_or_init(|| {
        let ram = MemoryRefreshKind::nothing().with_ram();
        let system = System::new_with_specifics(RefreshKind::nothing().with_memory(ram));
        let bytes = system.map_or(0, |system| system.total_memory());
        match u32::try_from(bytes / MB) {
            Ok(total) if total > 0 => total,
            _ => {
                tracing::warn!("this computer doesn't say how much memory it has; assuming 4 GB");
                ENOUGH_MB
            }
        }
    })
}

/// Prism's rule for a version that lists no default of its own: 4 GB, or two thirds of the memory of
/// a computer with less than 6 GB.
pub fn automatic_memory_mb(total_mb: u32) -> u32 {
    if total_mb < SMALL_COMPUTER_MB {
        total_mb * 2 / 3
    } else {
        ENOUGH_MB
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_computer_gives_the_game_two_thirds() {
        let given = [1000, 4096, 6143, 6144, 16_384].map(automatic_memory_mb);
        assert_eq!(given, [666, 2730, 4095, 4096, 4096]);
    }

    #[test]
    fn this_computer_has_memory() {
        // Less than 256 MB couldn't have built this test.
        assert!(total_memory_mb() > 256);
        assert_eq!(total_memory_mb(), total_memory_mb());
    }
}
