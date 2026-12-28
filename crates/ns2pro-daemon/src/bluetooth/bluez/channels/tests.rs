use super::*;

fn notifications() -> CharacteristicFlags {
    CharacteristicFlags {
        notify: true,
        ..Default::default()
    }
}

fn commands() -> CharacteristicFlags {
    CharacteristicFlags {
        write_without_response: true,
        ..Default::default()
    }
}

#[test]
fn pro_input_wins_in_every_discovery_order() {
    let pro = (PRO_UUID, notifications(), "pro");
    let common = (COMMON_UUID, notifications(), "common");
    let command = (COMMAND, commands(), "commands");

    for order in [
        [pro, common, command],
        [pro, command, common],
        [common, pro, command],
        [common, command, pro],
        [command, pro, common],
        [command, common, pro],
    ] {
        let mut candidates = Candidates::new();
        for (uuid, flags, handle) in order {
            candidates.consider(uuid, flags, handle);
        }

        let pair = candidates.finish().unwrap();
        assert_eq!(pair.input, "pro");
        assert_eq!(pair.input_uuid, PRO_UUID);
        assert_eq!(pair.command, "commands");
    }
}

#[test]
fn common_input_keeps_its_layout_when_pro_cannot_notify() {
    let mut candidates = Candidates::new();
    candidates.consider(PRO_UUID, commands(), "unusable");
    candidates.consider(COMMON_UUID, notifications(), "common");
    candidates.consider(COMMAND, commands(), "commands");

    let pair = candidates.finish().unwrap();
    assert_eq!(pair.input, "common");
    assert_eq!(pair.input_uuid, COMMON_UUID);
    assert_eq!(pair.command, "commands");
}

#[test]
fn missing_or_incompatible_channels_cannot_form_a_pair() {
    let write_with_response = CharacteristicFlags {
        write: true,
        ..Default::default()
    };
    let input = (PRO_UUID, notifications());
    let command = (COMMAND, commands());

    for records in [
        &[input][..],
        &[command],
        &[input, (COMMAND, write_with_response)],
        &[(COMMON_UUID, commands()), command],
        &[("unrelated", notifications()), command],
    ] {
        let mut candidates = Candidates::new();
        for &(uuid, flags) in records {
            candidates.consider(uuid, flags, ());
        }

        assert!(matches!(candidates.finish(), Err(Fault::Missing)));
    }
}
