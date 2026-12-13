//! The browser demo's engine server: `SYNKOPA_WEB_ADDR` (default 127.0.0.1:8787) and
//! `SYNKOPA_WEB_MAX_SESSIONS` (default 3). See `wave_app::web`.

fn main() -> std::io::Result<()> {
    wave_app::web::serve(wave_app::web::Config::from_env())
}
