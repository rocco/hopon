use std::{
    process::{Child, Command, Stdio},
    time::Duration,
};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn executable_starts_runs_migrations_and_serves_http() {
    let directory = tempfile::tempdir().unwrap();
    let reservation = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = reservation.local_addr().unwrap();
    drop(reservation);
    let mut server = Server(
        Command::new(env!("CARGO_BIN_EXE_hopon"))
            .envs(
                dotenvy::from_path_iter(concat!(env!("CARGO_MANIFEST_DIR"), "/.env.example"))
                    .unwrap()
                    .collect::<Result<std::collections::HashMap<_, _>, _>>()
                    .unwrap(),
            )
            .args([
                "--env-file",
                concat!(env!("CARGO_MANIFEST_DIR"), "/.env.example"),
            ])
            .env("LISTEN_ADDR", address.to_string())
            .env("DATABASE_PATH", directory.path().join("smoke.sqlite"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(1))
        .build()
        .unwrap();
    let base = format!("http://{address}");
    let mut ready = false;
    for _ in 0..100 {
        if client
            .get(format!("{base}/health/ready"))
            .send()
            .await
            .is_ok_and(|response| response.status().is_success())
        {
            ready = true;
            break;
        }
        assert!(
            server.0.try_wait().unwrap().is_none(),
            "Server exited before becoming ready"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(ready, "Server did not become ready");
    assert!(directory.path().join("smoke.sqlite").exists());
    let health = Command::new(env!("CARGO_BIN_EXE_hopon"))
        .args(["healthcheck", "--port"])
        .arg(address.port().to_string())
        .status()
        .unwrap();
    assert!(health.success());
    let response = client
        .post(format!("{base}/v1/subscriptions"))
        .json(&serde_json::json!({"email": "invalid", "turnstileToken": "invalid"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    assert_eq!(response.headers()["cache-control"], "no-store");
}
