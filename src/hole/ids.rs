//! Names and times for new things.

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("macOS gives out random bytes");
    bytes
}

/// Eight hexadecimal digits.
pub fn short() -> String {
    random::<4>().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A random UUID, as the original gives to cards.
pub fn uuid() -> String {
    let mut bytes = random::<16>();
    (bytes[6], bytes[8]) = (bytes[6] & 0x0f | 0x40, bytes[8] & 0x3f | 0x80);
    let digits: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &digits[..8], &digits[8..12], &digits[12..16], &digits[16..20], &digits[20..])
}

const LETTERS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// Random letters and digits, for names of files.
pub fn letters(count: usize) -> String {
    spell(&random::<16>()[..count.min(16)])
}

fn spell(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| LETTERS[*byte as usize % LETTERS.len()] as char).collect()
}

/// The id of a `show`, `mermaid` or `check` block.
pub fn block() -> String {
    spell(&random::<5>())
}

const ADJECTIVES: [&str; 64] = [
    "amber", "brave", "bright", "calm", "clever", "cloudy", "cosmic", "cozy", "curious", "dapper", "dreamy", "dusky", "electric", "emerald", "fable", "feisty", "gentle",
    "glimmering", "golden", "hidden", "honey", "indigo", "jolly", "kindred", "lilac", "lively", "lucky", "lunar", "merry", "mossy", "nimble", "opal", "peachy", "playful",
    "plucky", "quiet", "radiant", "roaming", "rosy", "secret", "silver", "sleepy", "solar", "sparkly", "spry", "starry", "sunny", "swift", "teal", "tender", "tiny", "tranquil",
    "velvet", "violet", "wandering", "warm", "whimsy", "wild", "willow", "wise", "witty", "wondering", "woodland", "zesty",
];
const NOUNS: [&str; 64] = [
    "acorn", "badger", "biscuit", "breeze", "brook", "burrow", "button", "candle", "carrot", "comet", "cricket", "dandelion", "daydream", "dewdrop", "feather", "fern", "firefly",
    "fox", "galaxy", "garden", "hare", "hazelnut", "hedgehog", "horizon", "jellybean", "kettle", "lantern", "lark", "meadow", "meteor", "moonbeam", "mushroom", "nest", "noodle",
    "otter", "pebble", "picnic", "pocket", "puddle", "quill", "rabbit", "rainbow", "ripple", "rocket", "scone", "shadow", "sparrow", "sprout", "starlight", "teacup", "thimble",
    "thunder", "toast", "truffle", "tulip", "tunnel", "waffle", "walnut", "whisker", "willow", "wonder", "wren", "yarrow", "zeppelin",
];

/// The id of a new Rabbithole, such as `sunny-otter-4k2x9a`.
pub fn whimsical() -> String {
    let bytes = random::<8>();
    format!("{}-{}-{}", ADJECTIVES[bytes[0] as usize % 64], NOUNS[bytes[1] as usize % 64], spell(&bytes[2..]))
}

/// The time now, written as the original does: `2026-01-02T03:04:05.678Z`.
pub fn now() -> String {
    jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}
