//! The part of readsb-protobuf's `aircraft.pb` that the log needs.

#[derive(Clone, PartialEq, prost::Message)]
pub struct Update {
    /// Unix seconds. The only clock the tracker uses, so recordings replay exactly.
    #[prost(uint64, tag = "1")]
    pub now: u64,
    #[prost(message, repeated, tag = "15")]
    pub aircraft: Vec<Aircraft>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Aircraft {
    #[prost(uint32, tag = "1")]
    pub addr: u32,
    #[prost(string, tag = "2")]
    pub flight: String,
    /// Four octal digits packed as hex: squawk 7700 arrives as 0x7700.
    #[prost(uint32, tag = "3")]
    pub squawk: u32,
    #[prost(int32, tag = "5")]
    pub alt_baro: i32,
    #[prost(double, tag = "8")]
    pub lat: f64,
    #[prost(double, tag = "9")]
    pub lon: f64,
    /// 1 is on the ground.
    #[prost(int32, tag = "15")]
    pub air_ground: i32,
    #[prost(uint32, tag = "23")]
    pub gs: u32,
    /// Seconds since the position was last updated.
    #[prost(uint32, tag = "41")]
    pub seen_pos: u32,
    /// 0 to 2 carry a real ICAO address. Higher values are ground rebroadcasts or guesses.
    #[prost(int32, tag = "100")]
    pub addr_type: i32,
}

pub fn fetch(agent: &ureq::Agent, url: &str) -> anyhow::Result<Update> {
    let bytes = agent.get(url).call()?.body_mut().read_to_vec()?;
    Ok(prost::Message::decode(&bytes[..])?)
}
