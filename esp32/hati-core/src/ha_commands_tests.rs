use super::*;
use alloc::{string::ToString, vec};
use core::convert::Infallible;

struct Loopback;
impl Transport for Loopback {
    type Error = Infallible;
    fn exchange(&mut self, request: &[u8], output: &mut [u8]) -> Result<usize, Infallible> {
        assert_eq!(decode(request), Ok((1, "light.room", Command::Light(LightCommand::TurnOn))));
        Ok(document_wire::encode_response(output, SEND, 0, &9u64.to_le_bytes()).unwrap())
    }
}

#[test]
fn typed_commands_round_trip_and_client_returns_assigned_id() {
    let commands = vec![
        ("light.room", Command::Light(LightCommand::TurnOn)),
        ("switch.room", Command::Light(LightCommand::TurnOff)),
        ("input_boolean.guest_mode", Command::Light(LightCommand::TurnOn)),
        ("input_boolean.guest_mode", Command::Light(LightCommand::TurnOff)),
        ("light.room", Command::Light(LightCommand::Brightness(50))),
        ("light.room", Command::Light(LightCommand::ColorTemperature(4000))),
        ("light.room", Command::Light(LightCommand::Rgb(1, 2, 3))),
        ("scene.room", Command::SceneRun),
        ("climate.room", Command::ClimateTemperature(21.5)),
        ("climate.room", Command::ClimateRange { low: 18.0, high: 22.0 }),
        ("climate.room", Command::ClimateMode("heat_cool".to_string())),
        ("media_player.room", Command::MediaVolume(0)),
        ("media_player.room", Command::MediaVolume(55)),
        ("media_player.room", Command::MediaVolume(100)),
        ("media_player.room", Command::MediaPrevious),
        ("media_player.room", Command::MediaPlayPause),
        ("media_player.room", Command::MediaNext),
        ("media_player.room", Command::MediaMute(true)),
        ("select.room_preset", Command::SelectOption("Relax".into())),
        ("media_player.room", Command::MediaMute(false)),
    ];
    for (entity, command) in commands {
        let mut frame = [0; MAX_FRAME];
        let size = encode(1, entity, &command, &mut frame).unwrap();
        assert_eq!(decode(&frame[..size]), Ok((1, entity, command.clone())));
        if !matches!(command, Command::ClimateMode(_)) {
            assert_eq!(decode(&frame[..size - 1]), Err(DecodeError::Invalid));
        }
    }
    let mut client = Client::new(Loopback);
    assert_eq!(client.send(1, "light.room", &Command::Light(LightCommand::TurnOn)).unwrap(), 9);
}

#[test]
fn rejects_malformed_parameters_and_incompatible_entities() {
    let mut frame = [0; MAX_FRAME];
    assert_eq!(encode(1, "switch.room", &Command::Light(LightCommand::Brightness(50)), &mut frame), None);
    assert_eq!(encode(1, "climate.room", &Command::ClimateTemperature(f64::NAN), &mut frame), None);
    assert_eq!(encode(1, "media_player.room", &Command::MediaVolume(101), &mut frame), None);
    assert_eq!(encode(1, "light.room", &Command::MediaVolume(50), &mut frame), None);
    assert_eq!(encode(1, "light.room", &Command::MediaNext, &mut frame), None);
    let size = encode(1, "media_player.room", &Command::MediaMute(true), &mut frame).unwrap();
    frame[size - 1] = 2;
    assert_eq!(decode(&frame[..size]), Err(DecodeError::Invalid));
    assert_eq!(encode(1, "light.room", &Command::Light(LightCommand::Brightness(0)), &mut frame), None);
    assert_eq!(encode(0, "light.room", &Command::Light(LightCommand::TurnOn), &mut frame), None);
    assert_eq!(decode(&[VERSION, SEND, 0, 20]), Err(DecodeError::Invalid));
    assert_eq!(decode(&[VERSION + 1, SEND, 0, 0]), Err(DecodeError::Invalid));
    let size = encode(1, "light.room", &Command::Light(LightCommand::TurnOn), &mut frame).unwrap();
    frame[size] = 0;
    assert_eq!(decode(&frame[..size + 1]), Err(DecodeError::Invalid));
}
