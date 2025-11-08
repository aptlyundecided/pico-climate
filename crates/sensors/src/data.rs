use crate::SensorStatus;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SensorData {
    name: &'static str,
    sensor_value: f32,
    translated_value: f32,
    status: SensorStatus,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum SensorError {
    OutOfOrder,
    InvalidValue,
}

impl Default for SensorData {
    fn default() -> Self {
        Self {
            name: "",
            sensor_value: 0.0,
            translated_value: 0.0,
            status: SensorStatus::Dormant,
        }
    }
}

impl SensorData {
    pub fn with_name(name: &'static str) -> Self {
        Self {
            name,
            ..Self::default()
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn value(&self) -> f32 {
        self.sensor_value
    }

    pub fn translated(&self) -> f32 {
        self.translated_value
    }

    pub fn status(&self) -> SensorStatus {
        self.status
    }

    pub fn begin_read(&mut self) {
        self.status = SensorStatus::Reading;
    }

    pub fn finish_read(&mut self, value: f32) -> Result<(), SensorError> {
        if self.status != SensorStatus::Reading {
            return Err(SensorError::OutOfOrder);
        }
        if !value.is_finite() {
            return Err(SensorError::InvalidValue);
        }
        self.sensor_value = value;
        self.translated_value = value; // placeholder for translation hook
        self.status = SensorStatus::Waiting;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensor_read_flow_updates_fields() {
        let mut d = SensorData::default();
        d.begin_read();
        d.finish_read(12.5).unwrap();
        assert_eq!(d.value(), 12.5, "Expected value to be 12.5");
        assert_eq!(d.translated(), 12.5, "Expected translated value to be 12.5");
        assert_eq!(
            d.status(),
            SensorStatus::Waiting,
            "Expected status to be Waiting"
        );
    }

    #[test]
    fn finish_read_without_begin_is_rejected() {
        let mut d = SensorData::default();
        let err = d.finish_read(42.0).unwrap_err();
        assert_eq!(err, SensorError::OutOfOrder);
    }

    #[test]
    fn values_remain_consistent_after_finish_read() {
        let mut d = SensorData::default();
        d.begin_read();
        d.finish_read(10.0).unwrap();
        assert_eq!(d.value(), d.translated());
    }

    #[test]
    fn lifecycle_enforced_begin_then_finish() {
        let mut d = SensorData::default();
        assert_eq!(d.status(), SensorStatus::Dormant);
        d.begin_read();
        assert_eq!(d.status(), SensorStatus::Reading);
        d.finish_read(5.0).unwrap();
        assert_eq!(d.status(), SensorStatus::Waiting);
    }

    #[test]
    fn rejects_non_finite_values() {
        let mut d = SensorData::default();
        d.begin_read();
        let err = d.finish_read(f32::NAN).unwrap_err();
        assert_eq!(err, SensorError::InvalidValue);
    }
}
