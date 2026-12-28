use super::*;
use crate::bluetooth::recovery::watch_sleep;
use tokio::time::sleep;
use zbus::Connection;

const PATH: &str = "/org/freedesktop/login1";

struct LoginManager(bool);

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl LoginManager {
    #[zbus(property)]
    fn preparing_for_sleep(&self) -> bool {
        self.0
    }
}

async fn replace_manager(sleeping: Option<bool>) -> Connection {
    let mut builder = zbus::connection::Builder::session().unwrap();
    if let Some(value) = sleeping {
        builder = builder.serve_at(PATH, LoginManager(value)).unwrap();
    }

    builder
        .name("org.freedesktop.login1")
        .unwrap()
        .allow_name_replacements(true)
        .replace_existing_names(true)
        .build()
        .await
        .unwrap()
}

async fn wait_for_sleep_state(state: &Mutex<Playback>, sleeping: bool) {
    timeout(Duration::from_secs(3), async {
        while state.lock().unwrap().bluetooth.sleeping != sleeping {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("logind state did not reach the Bluetooth worker");
}

async fn signal(manager: &Connection, sleeping: bool) {
    manager
        .emit_signal(
            None::<&str>,
            PATH,
            "org.freedesktop.login1.Manager",
            "PrepareForSleep",
            &(sleeping,),
        )
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires a private dbus-run-session used for both bus addresses"]
async fn logind_restart_recovers_without_a_resume_signal() {
    let private = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
    assert!(!private.is_empty());
    assert_eq!(std::env::var("DBUS_SYSTEM_BUS_ADDRESS").unwrap(), private);

    let (state, attempt, _changes) = connecting();
    {
        let mut service = state.lock().unwrap();
        let report = ns2pro_protocol::decode_ble(PRO_UUID, &packet(PRO_UUID, "button-A")).unwrap();
        service
            .bluetooth_report(&attempt, report, NativeInput::Usable)
            .unwrap();
        assert_eq!(service.current.input.pressed, [Button::A]);
    }

    let first = replace_manager(Some(true)).await;
    let exercise = async {
        // A newly observed owner may already be preparing for sleep.
        wait_for_sleep_state(&state, true).await;
        {
            let service = state.lock().unwrap();
            assert_eq!(service.current.input, Snapshot::default().input);
            assert!(service.bluetooth.retry.is_some());
            assert!(service.bluetooth.attempt.is_none());
        }

        let awake = replace_manager(Some(false)).await;
        wait_for_sleep_state(&state, false).await;
        first.close().await.unwrap();

        let sleeping = replace_manager(Some(true)).await;
        wait_for_sleep_state(&state, true).await;
        awake.close().await.unwrap();
        {
            let mut service = state.lock().unwrap();
            assert_eq!(service.bluetooth.retries, 1);
            service.disconnect().unwrap();
        }

        signal(&sleeping, false).await;
        wait_for_sleep_state(&state, false).await;
        signal(&sleeping, true).await;
        wait_for_sleep_state(&state, true).await;
        sleeping.close().await.unwrap();
        wait_for_sleep_state(&state, false).await;

        // An owner without a working property endpoint must still deliver
        // signals. Repeat until the watcher has subscribed to this owner.
        let silent = replace_manager(None).await;
        timeout(Duration::from_secs(2), async {
            while !state.lock().unwrap().bluetooth.sleeping {
                signal(&silent, true).await;
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();

        let _replacement = replace_manager(None).await;
        wait_for_sleep_state(&state, false).await;

        let mut service = state.lock().unwrap();
        assert!(service.bluetooth.retry.is_none());
        assert!(service.bluetooth.saved.automatic.is_none());
        service.start_discovery().unwrap();
    };

    tokio::select! {
        _ = watch_sleep(&state) => panic!("sleep watcher exited"),
        _ = exercise => (),
    }
}
