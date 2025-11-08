#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SensorStatus {
    Dormant,
    Reading,
    Waiting,
}
