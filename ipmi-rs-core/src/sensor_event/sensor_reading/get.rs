use crate::{
    connection::{Address, IpmiCommand, Message, NotEnoughData, RequestTargetAddress},
    storage::sdr::record::{SensorKey, SensorNumber},
};

use super::RawSensorReading;

impl RawSensorReading {
    pub(crate) fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < 2 {
            return None;
        }

        let reading = data[0];

        // Bit indicates that all event messages are enabled => must negate result
        let all_event_messages_disabled = (data[1] & 0x80) != 0x80;

        // Bit indicates that sensor scanning is enabled => must negate result
        let scanning_disabled = (data[1] & 0x40) != 0x40;

        let reading_or_state_unavailable = (data[1] & 0x20) == 0x20;

        let offset_data_1 = data.get(2).copied();
        let offset_data_2 = data.get(3).copied();

        Some(Self {
            reading,
            all_event_messages_disabled,
            scanning_disabled,
            reading_or_state_unavailable,
            offset_data_1,
            offset_data_2,
        })
    }
}

pub struct GetSensorReading {
    sensor_number: SensorNumber,
    target: RequestTargetAddress,
}

impl GetSensorReading {
    pub fn new(sensor_number: SensorNumber, target: RequestTargetAddress) -> Self {
        Self {
            sensor_number,
            target,
        }
    }

    pub fn for_sensor_key(value: &SensorKey) -> Self {
        Self {
            sensor_number: value.sensor_number,
            target: RequestTargetAddress::BmcOrIpmb(
                Address(value.owner_id.into()),
                value.owner_channel,
                value.owner_lun,
            ),
        }
    }
}

impl From<GetSensorReading> for Message {
    fn from(value: GetSensorReading) -> Self {
        Message::new_request(
            crate::connection::NetFn::SensorEvent,
            0x2D,
            vec![value.sensor_number.get()],
        )
    }
}

impl IpmiCommand for GetSensorReading {
    type Output = RawSensorReading;

    type Error = NotEnoughData;

    fn parse_success_response(data: &[u8]) -> Result<Self::Output, Self::Error> {
        RawSensorReading::parse(data).ok_or(NotEnoughData)
    }

    fn target(&self) -> RequestTargetAddress {
        self.target
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::{Channel, LogicalUnit};

    #[test]
    fn sensor_owner_logical_unit_is_preserved_in_command_target() {
        let key = SensorKey::parse(&[0x20, 0x02, 0x04]).expect("sensor key");
        let command = GetSensorReading::for_sensor_key(&key);
        assert_eq!(
            command.target(),
            RequestTargetAddress::BmcOrIpmb(Address(0x20), Channel::Primary, LogicalUnit::Two),
        );
    }
}
