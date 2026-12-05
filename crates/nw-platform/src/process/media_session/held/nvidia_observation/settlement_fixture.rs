//! Exercise process capacity while Windows holds the original reservation marker.
use super::*;
use crate::claims::NvidiaReservation;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use windows_sys::Win32::{
    Foundation::ERROR_SHARING_VIOLATION,
    Storage::FileSystem::{DELETE, FILE_GENERIC_READ},
};

struct ProcessPermit(Option<OwnedSemaphorePermit>);

impl SessionCharge for ProcessPermit {
    fn mark_uncertain(&mut self) {
        self.0.take().unwrap().forget();
    }

    fn release(self: Box<Self>, closed: &ClosedSession) {
        assert!(closed.native_child_settled());
    }
}

enum Proof {
    Complete,
    Incomplete,
    Retained,
}

async fn fixture_child(
    binary: &Path,
    executable_sha256: [u8; 32],
    cancel: &CancellationToken,
) -> ClosedSession {
    let session = MediaProcessSession::spawn_native(
        None,
        SeekableInvocationSpec {
            program: binary.to_owned(),
            args: vec!["--list".into()],
            executable_sha256,
            profile_id: "nvidia-system-device-query-fixture".into(),
            compute: None,
        },
        StdoutMode::Capture { limit: 64 * 1024 },
        SessionPolicy::byte_fixture(),
        Box::new(QueryCharge),
        cancel.child_token(),
        false,
    )
    .await
    .unwrap_or_else(|failure| panic!("{}", failure.cause));
    let settled = session
        .finish()
        .await
        .unwrap_or_else(|failure| panic!("{}", failure.cause));
    assert_eq!(settled.output.exit_code, Some(0));
    assert!(String::from_utf8_lossy(&settled.output.stdout).contains("test"));
    assert!(settled.closed.native_child_settled());
    settled.closed
}

impl MediaProcessSession {
    pub(crate) fn reservation_query_cleanup_cases(
        root: &Path,
        acquire: impl Fn(&Path) -> Result<NvidiaReservation>,
        cancel: &CancellationToken,
    ) {
        let binary = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        let identity = crate::files::identity(&binary, cancel).unwrap();
        let mut executable_sha256 = [0; 32];
        hex::decode_to_slice(identity.sha256, &mut executable_sha256).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for (name, proof) in [
            ("complete-query", Proof::Complete),
            ("incomplete-query", Proof::Incomplete),
            ("retained-query", Proof::Retained),
        ] {
            let directory = crate::security::private_directory(&root.join(name)).unwrap();
            let reservation = acquire(&directory).unwrap();
            let marker = directory.join("nvidia-device-v1.active");
            let original = std::fs::read(&marker).unwrap();
            let deny_delete = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&marker)
                .unwrap();
            let delete_error = OpenOptions::new()
                .access_mode(DELETE | FILE_GENERIC_READ)
                .share_mode(FILE_SHARE_READ)
                .open(&marker)
                .unwrap_err();
            assert_eq!(
                delete_error.raw_os_error(),
                Some(ERROR_SHARING_VIOLATION as i32)
            );
            let pool = Arc::new(Semaphore::new(1));
            let permit = ProcessPermit(Some(pool.clone().try_acquire_owned().unwrap()));
            let mut closed = runtime.block_on(fixture_child(&binary, executable_sha256, cancel));
            assert_eq!(pool.available_permits(), 0);
            let complete = matches!(proof, Proof::Complete);
            let retained = matches!(proof, Proof::Retained);
            let settlement = match proof {
                Proof::Complete => Settlement::Closed(closed),
                Proof::Incomplete => {
                    closed.facts.outputs_joined = false;
                    Settlement::Closed(closed)
                }
                Proof::Retained => Settlement::Retained(closed.id()),
            };
            let outcome = runtime.block_on(abandon_before_run(
                reservation,
                Box::new(permit),
                SessionPolicy::byte_fixture(),
                SessionFailure {
                    cause: error(
                        "GPU_DEVICE_CHANGED",
                        "The fixture changed the device driver",
                    ),
                    settlement,
                },
            ));
            assert_eq!(
                outcome.err().unwrap().code,
                if retained {
                    "SESSION_SETTLEMENT_UNCERTAIN"
                } else {
                    "GPU_RESERVATION_UNCERTAIN"
                }
            );
            assert_eq!(pool.available_permits(), usize::from(complete));
            assert_eq!(std::fs::read(&marker).unwrap(), original);
            drop(deny_delete);
            assert_eq!(
                acquire(&directory).err().unwrap().code,
                "GPU_RESERVATION_UNCERTAIN"
            );
        }
    }
}
