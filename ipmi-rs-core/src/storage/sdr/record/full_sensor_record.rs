use std::num::NonZeroU8;

use super::*;

#[derive(Debug, Clone)]

pub struct FullSensorRecord {
    common: SensorRecordCommon,
    pub analog_data_format: Option<DataFormat>,
    pub linearization: Linearization,
    pub m: i16,
    pub tolerance: u8,
    pub b: i16,
    pub accuracy: u16,
    pub accuracy_exponent: u8,
    pub direction: Direction,
    pub result_exponent: i8,
    pub b_exponent: i8,
    nominal_reading: Option<u8>,
    normal_maximum: Option<u8>,
    normal_minimum: Option<u8>,
    max_reading: u8,
    min_reading: u8,
    upper_non_recoverable_threshold: u8,
    upper_critical_threshold: u8,
    upper_non_critical_threshold: u8,
    lower_non_recoverable_threshold: u8,
    lower_critical_threshold: u8,
    lower_non_critical_threshold: u8,
    pub positive_going_threshold_hysteresis_value: Option<NonZeroU8>,
    pub negative_going_threshold_hysteresis_value: Option<NonZeroU8>,
    pub oem_data: u8,
}

impl WithSensorRecordCommon for FullSensorRecord {
    fn common(&self) -> &SensorRecordCommon {
        &self.common
    }
}

impl DirectionalSensor for FullSensorRecord {
    fn direction(&self) -> &Direction {
        &self.direction
    }
}

impl FullSensorRecord {
    pub fn parse(record_data: &[u8]) -> Result<Self, ParseError> {
        let sensor_units_1 = *record_data.get(15).ok_or(ParseError::NotEnoughData)?;

        let analog_data_format = match (sensor_units_1 >> 6) & 0x03 {
            0b00 => Some(DataFormat::Unsigned),
            0b01 => Some(DataFormat::OnesComplement),
            0b10 => Some(DataFormat::TwosComplement),
            0b11 => None,
            _ => unreachable!(),
        };

        let (mut common, record_data) = SensorRecordCommon::parse_without_id(record_data)?;

        if record_data.len() < 25 {
            return Err(ParseError::NotEnoughData);
        }

        let linearization = record_data[0];
        let linearization = Linearization::from(linearization & 0x7F);

        let m_lsb = record_data[1];
        let m_msb_tolerance = record_data[2];
        let m_sign = if m_msb_tolerance & 0x80 == 0x80 {
            0b11111100
        } else {
            0
        };

        let m = i16::from_le_bytes([m_lsb, m_sign | (m_msb_tolerance >> 6)]);

        let tolerance = m_msb_tolerance & 0x3F;

        let b_lsb = record_data[3];
        let b_msb_accuracy_lsb = record_data[4];

        let b_sign = if b_msb_accuracy_lsb & 0x80 == 0x80 {
            0b11111100
        } else {
            0
        };
        let b = i16::from_le_bytes([b_lsb, b_sign | (b_msb_accuracy_lsb >> 6)]);

        let accuracy_msb_accuracy_exp_sensor_dir = record_data[5];

        let accuracy = (u16::from(accuracy_msb_accuracy_exp_sensor_dir >> 4) << 6)
            | u16::from(b_msb_accuracy_lsb & 0x3f);

        let accuracy_exponent = (accuracy_msb_accuracy_exp_sensor_dir >> 2) & 0x3;

        let direction = Direction::try_from(accuracy_msb_accuracy_exp_sensor_dir & 0b11)?;

        let r_exp_b_exp = record_data[6];

        let r_sign = if r_exp_b_exp & 0x80 == 0x80 {
            0b11111000
        } else {
            0
        };
        let result_exponent = (r_sign | ((r_exp_b_exp >> 4) & 0x7)) as i8;

        let b_sign = if r_exp_b_exp & 0x8 == 0x8 {
            0b11111000
        } else {
            0
        };
        let b_exponent = (b_sign | (r_exp_b_exp & 0x7)) as i8;

        let analog_characteristics = record_data[7];

        let nominal_reading = record_data[8];
        let nominal_reading = if (analog_characteristics & 0x1) == 0x1 {
            Some(nominal_reading)
        } else {
            None
        };

        let normal_maximum = record_data[9];
        let normal_maximum = if (analog_characteristics & 0x2) == 0x2 {
            Some(normal_maximum)
        } else {
            None
        };

        let normal_minimum = record_data[10];
        let normal_minimum = if (analog_characteristics & 0x4) == 0x4 {
            Some(normal_minimum)
        } else {
            None
        };

        let max_reading = record_data[11];
        let min_reading = record_data[12];

        let upper_non_recoverable_threshold = record_data[13];
        let upper_critical_threshold = record_data[14];
        let upper_non_critical_threshold = record_data[15];
        let lower_non_recoverable_threshold = record_data[16];
        let lower_critical_threshold = record_data[17];
        let lower_non_critical_threshold = record_data[18];
        let positive_going_threshold_hysteresis_value = NonZeroU8::new(record_data[19]);
        let negative_going_threshold_hysteresis_value = NonZeroU8::new(record_data[20]);

        // Two reserved bytes in between

        let oem_data = record_data[23];

        let id_string_type_len = record_data[24];
        let id_string_bytes = &record_data[25..];

        let id_string = TypeLengthRaw::new(id_string_type_len, id_string_bytes).try_into()?;

        common.set_id(id_string);

        Ok(Self {
            common,
            analog_data_format,
            linearization,
            m,
            tolerance,
            b,
            accuracy,
            accuracy_exponent,
            direction,
            result_exponent,
            b_exponent,
            nominal_reading,
            normal_maximum,
            normal_minimum,
            max_reading,
            min_reading,
            upper_non_recoverable_threshold,
            upper_critical_threshold,
            upper_non_critical_threshold,
            lower_non_recoverable_threshold,
            lower_critical_threshold,
            lower_non_critical_threshold,
            positive_going_threshold_hysteresis_value,
            negative_going_threshold_hysteresis_value,
            oem_data,
        })
    }

    pub fn threshold(&self, kind: ThresholdKind) -> Threshold {
        let readable = self.capabilities().threshold_access.readable(kind);
        let settable = self.capabilities().threshold_access.settable(kind);

        let asserts = self
            .capabilities()
            .assertion_threshold_events
            .for_kind(kind);
        let deasserts = self
            .capabilities()
            .deassertion_threshold_events
            .for_kind(kind);

        Threshold {
            kind,
            readable,
            settable,
            event_assert_going_high: asserts.contains(&EventKind::GoingHigh),
            event_assert_going_low: asserts.contains(&EventKind::GoingLow),
            event_deassert_going_high: deasserts.contains(&EventKind::GoingHigh),
            event_deassert_going_low: deasserts.contains(&EventKind::GoingLow),
        }
    }

    /// Convert a raw analog reading to its engineering value using IPMI 2.0
    /// table 43-1 and the record's linearization function. Dynamic/OEM
    /// conversions requiring additional reading factors are not represented
    /// by the fixed SDR coefficients and return None.
    pub fn numeric_reading(&self, value: u8) -> Option<f64> {
        let raw = match self.analog_data_format? {
            DataFormat::Unsigned => f64::from(value),
            DataFormat::OnesComplement if value & 0x80 != 0 => -f64::from(!value),
            DataFormat::OnesComplement => f64::from(value),
            DataFormat::TwosComplement => f64::from(value as i8),
        };
        let scaled = f64::from(self.m).mul_add(
            raw,
            f64::from(self.b) * 10_f64.powi(i32::from(self.b_exponent)),
        ) * 10_f64.powi(i32::from(self.result_exponent));
        let result = match self.linearization {
            Linearization::Linear => scaled,
            Linearization::Ln => scaled.ln(),
            Linearization::Log10 => scaled.log10(),
            Linearization::Log2 => scaled.log2(),
            Linearization::E => scaled.exp(),
            Linearization::Exp10 => 10_f64.powf(scaled),
            Linearization::Exp2 => scaled.exp2(),
            Linearization::OneOverX => scaled.recip(),
            Linearization::Sqr => scaled * scaled,
            Linearization::Cube => scaled * scaled * scaled,
            Linearization::Sqrt => scaled.sqrt(),
            Linearization::CubeRoot => scaled.cbrt(),
            Linearization::Oem(_) | Linearization::Unknown(_) => return None,
        };
        result.is_finite().then_some(result)
    }

    fn convert(&self, value: u8) -> Option<Value> {
        Some(Value::new(
            self.common().sensor_units,
            self.numeric_reading(value)?,
        ))
    }

    pub fn display_reading(&self, value: u8) -> Option<String> {
        self.convert(value).map(|v| v.display(true))
    }

    pub fn nominal_value(&self) -> Option<Value> {
        self.convert(self.nominal_reading?)
    }

    pub fn normal_max(&self) -> Option<Value> {
        self.convert(self.normal_maximum?)
    }

    pub fn normal_min(&self) -> Option<Value> {
        self.convert(self.normal_minimum?)
    }

    pub fn max_reading(&self) -> Option<Value> {
        self.convert(self.max_reading)
    }

    pub fn min_reading(&self) -> Option<Value> {
        self.convert(self.min_reading)
    }

    pub fn positive_going_hysteresis(&self) -> Option<Value> {
        let value = self.positive_going_threshold_hysteresis_value?;
        self.convert(value.get())
    }

    pub fn upper_non_recoverable_threshold(&self) -> Option<Value> {
        self.convert(self.upper_non_recoverable_threshold)
    }

    pub fn upper_critical_threshold(&self) -> Option<Value> {
        self.convert(self.upper_critical_threshold)
    }

    pub fn upper_non_critical_threshold(&self) -> Option<Value> {
        self.convert(self.upper_non_critical_threshold)
    }

    pub fn lower_non_recoverable_threshold(&self) -> Option<Value> {
        self.convert(self.lower_non_recoverable_threshold)
    }

    pub fn lower_critical_threshold(&self) -> Option<Value> {
        self.convert(self.lower_critical_threshold)
    }

    pub fn lower_non_critical_threshold(&self) -> Option<Value> {
        self.convert(self.lower_non_critical_threshold)
    }

    pub fn negative_going_threshold_hysteresis(&self) -> Option<Value> {
        let value = self.negative_going_threshold_hysteresis_value?;
        self.convert(value.get())
    }
}

#[cfg(test)]
mod numeric_tests {
    use super::*;

    fn record(linearization: u8) -> [u8; 43] {
        let mut bytes = [0; 43];
        bytes[7] = 1; // temperature
        bytes[8] = 1; // threshold
        bytes[18] = linearization;
        bytes[19] = 1; // M = 1
        bytes[42] = 0xc0; // empty 8-bit ID
        bytes
    }

    #[test]
    fn fixed_linearizations_match_ipmi_wire_codes() {
        for (code, raw, expected) in [
            (0, 7, 7.0),
            (1, 1, 0.0),
            (2, 100, 2.0),
            (3, 8, 3.0),
            (4, 0, 1.0),
            (5, 2, 100.0),
            (6, 3, 8.0),
            (7, 2, 0.5),
            (8, 3, 9.0),
            (9, 2, 8.0),
            (10, 9, 3.0),
            (11, 8, 2.0),
        ] {
            let sensor = FullSensorRecord::parse(&record(code)).expect("fixture");
            let actual = sensor.numeric_reading(raw).expect("finite value");
            assert!((actual - expected).abs() < 1e-12, "code {code}: {actual}");
        }
        for code in [12, 0x70, 0x71, 0x7f] {
            let sensor = FullSensorRecord::parse(&record(code)).expect("fixture");
            assert_eq!(sensor.numeric_reading(1), None);
        }
        let sensor = FullSensorRecord::parse(&record(7)).expect("fixture");
        assert_eq!(sensor.numeric_reading(0), None);
    }

    #[test]
    fn signed_coefficients_and_readings_preserve_ipmi_bit_fields() {
        let mut bytes = record(0);
        bytes[19] = 0xff;
        bytes[20] = 0xc0; // M = -1, not -513
        bytes[21] = 0;
        bytes[22] = 0x80 | 0x15; // B = -512; accuracy low bits
        bytes[23] = 0xa0; // accuracy high bits
        let sensor = FullSensorRecord::parse(&bytes).expect("fixture");
        assert_eq!(sensor.m, -1);
        assert_eq!(sensor.b, -512);
        assert_eq!(sensor.accuracy, 0x295);
        assert_eq!(sensor.numeric_reading(2), Some(-514.0));

        let mut bytes = record(0);
        bytes[15] = 0x40; // ones' complement
        let sensor = FullSensorRecord::parse(&bytes).expect("fixture");
        assert_eq!(sensor.numeric_reading(7), Some(7.0));
        assert_eq!(sensor.numeric_reading(0xfe), Some(-1.0));
        assert_eq!(sensor.numeric_reading(0xff), Some(0.0));
        bytes[15] = 0x80; // two's complement
        let sensor = FullSensorRecord::parse(&bytes).expect("fixture");
        assert_eq!(sensor.numeric_reading(0x80), Some(-128.0));
    }

    #[test]
    fn truncated_records_and_id_strings_return_parse_errors() {
        let bytes = record(0);
        for len in 0..bytes.len() {
            assert!(
                FullSensorRecord::parse(&bytes[..len]).is_err(),
                "length {len}"
            );
        }
        let mut bytes = bytes;
        bytes[42] = 0xc2;
        assert!(FullSensorRecord::parse(&bytes).is_err());
    }
}
