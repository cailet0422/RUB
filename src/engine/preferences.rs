//! Servo preferences that must be fixed before any view or network thread starts.
use crate::hooks::WinKind;
use crate::store::{Settings, Store};
use servo::{Opts, Preferences, UserAgentPlatform};

pub fn build(store: &Store, kind: WinKind) -> (Opts, Preferences) {
    let private = kind == WinKind::Incognito;
    let profile = store.dir.join("servo");
    if !private {
        let _ = std::fs::create_dir_all(&profile);
    }
    let opts = Opts {
        temporary_storage: private,
        config_dir: (!private).then_some(profile),
        // The experimental Servo process model isn't a production sandbox.
        // Retain it as an opt-in for testing content-process isolation.
        multiprocess: std::env::var_os("RUB_MULTIPROCESS").is_some(),
        ..Opts::default()
    };
    let cpus = std::thread::available_parallelism().map_or(2, |n| n.get() as u64);
    let mut prefs = web_preferences(&store.settings, cpus);
    // ICE candidates can expose local network addresses. Do not circumvent
    // an HTTP proxy or let private profiles inherit ordinary peer connections.
    prefs.dom_webrtc_enabled = store.settings.webrtc_data_channels
        && !private && matches!(store.settings.proxy_mode.as_str(), "system" | "direct")
        && prefs.network_http_proxy_uri.is_empty() && prefs.network_https_proxy_uri.is_empty()
        && ["webrtcbin", "sctpenc", "sctpdec", "dtlssrtpenc", "dtlssrtpdec",
            "nicesrc", "nicesink", "rtpbin"]
            .iter().all(|element| gstreamer::ElementFactory::find(element).is_some());
    if kind == WinKind::Mobile {
        prefs.user_agent = UserAgentPlatform::Android.to_user_agent_string();
    }
    (opts, prefs)
}

fn web_preferences(settings: &Settings, cpus: u64) -> Preferences {
    let mut prefs = Preferences {
        // Keep visible pages responsive while limiting per-painter allocations.
        layout_threads: cpus.clamp(1, 3),
        // Neutral coverage avoids RGB fringes on Linux composited surfaces,
        // particularly when text or its enclosing layer is transformed.
        #[cfg(target_os = "linux")]
        gfx_subpixel_text_antialiasing_enabled: false,
        // Container queries use the layout snapshot and bounded restyle passes
        // in the patched Servo and Stylo crates.
        layout_css_aspect_ratio_enabled: true,
        layout_css_font_variations_enabled: true,
        layout_css_writing_mode_enabled: true,
        layout_css_container_queries_enabled: true,
        layout_css_columns_enabled: true,
        layout_css_backdrop_filter_enabled: true,
        thread_pool_workers_max: cpus.clamp(1, 4),
        thread_pool_webrender_workers_max: (cpus / 2).clamp(1, 2),
        thread_pool_async_runtime_workers_max: cpus.clamp(1, 3),
        thread_pool_canvas_workers: cpus.saturating_sub(1).min(2),
        // URL limit. The network layer also caps retained HTTP body allocations.
        network_http_cache_size: 512,
        network_max_content_length: 512 * 1024,
        // Keep one nearby page live in each direction. Older entries reload.
        session_history_max_length: 1,
        dom_webgpu_enabled: settings.hw_accel,
        dom_webgl2_enabled: true,
        dom_crypto_subtle_enabled: true,
        dom_adoptedstylesheet_enabled: true,
        dom_canvas_capture_enabled: true,
        dom_composition_event_enabled: true,
        dom_fontface_enabled: true,
        dom_intersection_observer_enabled: true,
        // Use MathMLElement and its presentation hints for MathML namespace nodes.
        mathml_core_enabled: true,
        dom_offscreen_canvas_enabled: true,
        dom_visual_viewport_enabled: true,
        dom_web_animations_enabled: true,
        dom_indexeddb_enabled: true,
        dom_storage_manager_api_enabled: true,
        dom_permissions_enabled: true,
        dom_exec_command_enabled: true,
        // Patched plain text writes require a focused top-level trusted gesture.
        // Programmatic clipboard reads reject without accessing the OS.
        dom_async_clipboard_enabled: true,
        // Registering a script that outlives its owning view needs a separate
        // permission/partition model and a way to clear its storage.
        dom_serviceworker_enabled: false,
        ..Preferences::default()
    };
    crate::network_policy::configure(settings, &mut prefs);
    prefs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn honors_gpu_toggle_and_bounds_worker_pools() {
        let mut settings = Settings::default();
        let high = web_preferences(&settings, 128);
        assert!(high.dom_webgpu_enabled);
        assert_eq!(high.thread_pool_webrender_workers_max, 2);
        assert!(high.network_http_cache_size < Preferences::default().network_http_cache_size);
        settings.hw_accel = false;
        let low = web_preferences(&settings, 1);
        assert!(!low.dom_webgpu_enabled);
        assert_eq!(low.thread_pool_canvas_workers, 0);
        assert_eq!(low.thread_pool_webrender_workers_max, 1);
    }
}
