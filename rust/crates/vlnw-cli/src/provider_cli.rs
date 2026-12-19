// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! `velanawa provider ...` dan `velanawa model ...`.
//!
//! Paritas dengan `src/cli/commands/provider.ts`: teks, kunci JSON, dan kode
//! exit sama. Bedanya hanya transport: streaming lewat adapter Rust.

use std::path::Path;

use serde_json::{json, Value};

use crate::config::{ModelConfig, Protocol, ProviderConfig};
use crate::config_store::ConfigStore;
use crate::output;
use crate::paths::AppPaths;
use crate::provider::errors::ProviderError;
use crate::provider::presets;
use crate::provider::redact::truncate;
use crate::provider::registry::Registry;
use crate::provider::secret::env_secret_ref;
use crate::provider::{anthropic, openai, Adapter, AdapterContext, Event, Message, Request};
use crate::terminal::sanitize;
use crate::theme::{Color, Theme};

/// Opsi `provider add` (sama nama dengan flag Node).
#[derive(Debug, Default)]
pub struct AddOptions {
    pub protocol: Option<String>,
    pub base_url: Option<String>,
    pub api_key_env: Option<String>,
    pub no_auth: bool,
    pub name: Option<String>,
    pub timeout: Option<String>,
    pub headers: Vec<String>,
    pub models: Vec<String>,
    pub allow_insecure_http: bool,
    pub allow_private_network: bool,
}

fn load(config_dir: &Path) -> Result<Registry, crate::errors::VelanawaError> {
    Registry::load(ConfigStore::new(config_dir))
}

fn config_file(config_dir: &Path) -> String {
    ConfigStore::new(config_dir)
        .file_path
        .to_string_lossy()
        .to_string()
}

fn parse_header(raw: &str) -> Result<(String, String), crate::errors::VelanawaError> {
    let Some(separator) = raw.find(':') else {
        return Err(crate::errors::VelanawaError::new(
            "ERR_PROVIDER_HEADER_INVALID",
            format!("Header harus berformat \"Nama: Nilai\": {raw}"),
        ));
    };

    let name = raw[..separator].trim();
    let value = raw[separator + 1..].trim();
    if name.is_empty() {
        return Err(crate::errors::VelanawaError::new(
            "ERR_PROVIDER_HEADER_INVALID",
            format!("Nama header kosong pada: {raw}"),
        ));
    }

    Ok((name.to_string(), value.to_string()))
}

fn parse_timeout(raw: Option<&str>) -> Result<u64, crate::errors::VelanawaError> {
    let Some(raw) = raw else { return Ok(30_000) };

    raw.trim().parse::<u64>().map_err(|_| {
        crate::errors::VelanawaError::new(
            "ERR_PROVIDER_TIMEOUT_INVALID",
            format!("Timeout tidak valid: {raw}"),
        )
    })
}

/// Tanpa `--api-key-env` dan dengan `--no-auth`, provider disimpan tanpa auth.
fn secret_ref(options: &AddOptions) -> Result<String, crate::errors::VelanawaError> {
    if let Some(name) = &options.api_key_env {
        return env_secret_ref(name).map_err(ProviderError::into_velanawa);
    }

    if options.no_auth {
        return Ok(String::new());
    }

    Err(crate::errors::VelanawaError::new(
        "ERR_PROVIDER_FLAGS_MISSING",
        "provider add membutuhkan --api-key-env <VAR>, atau --no-auth untuk endpoint tanpa API key.",
    ))
}

fn protocol_from(raw: &str) -> Result<Protocol, crate::errors::VelanawaError> {
    Protocol::parse(raw).ok_or_else(|| {
        crate::errors::VelanawaError::new(
            "ERR_PROVIDER_PROTOCOL_INVALID",
            format!("Protokol tidak dikenal: {raw} (pakai openai-chat atau anthropic-messages)."),
        )
    })
}

fn missing_flags() -> crate::errors::VelanawaError {
    crate::errors::VelanawaError::new(
        "ERR_PROVIDER_FLAGS_MISSING",
        "provider add membutuhkan --protocol dan --base-url.",
    )
}

pub fn add(
    theme: &Theme,
    paths: &AppPaths,
    id: &str,
    options: &AddOptions,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let (Some(protocol), Some(base_url)) = (&options.protocol, &options.base_url) else {
        return Err(missing_flags());
    };

    let mut headers = std::collections::BTreeMap::new();
    for raw in &options.headers {
        let (name, value) = parse_header(raw)?;
        headers.insert(name, value);
    }

    let provider = ProviderConfig {
        id: id.to_string(),
        name: options.name.clone().unwrap_or_else(|| id.to_string()),
        protocol: protocol_from(protocol)?,
        base_url: base_url.clone(),
        api_key_ref: secret_ref(options)?,
        headers,
        timeout_ms: parse_timeout(options.timeout.as_deref())?,
        models: options
            .models
            .iter()
            .map(|model| ModelConfig {
                id: model.clone(),
                label: None,
                context_window: None,
                max_output_tokens: None,
                capabilities: None,
            })
            .collect(),
        enabled: true,
        allow_insecure_http: options.allow_insecure_http,
        allow_private_network: options.allow_private_network,
    };

    let mut registry = load(&paths.config_dir)?;
    let provider = registry.add(provider)?;

    if json_output {
        output::json(&json!({
            "added": provider,
            "configFile": config_file(&paths.config_dir),
        }));
        return Ok(0);
    }

    output::line(&theme.paint(
        Color::Success,
        &format!("Provider ditambahkan: {}", provider.id),
    ));
    output::line(&format!("  protokol  {}", provider.protocol.as_str()));
    output::line(&format!("  baseUrl   {}", sanitize(&provider.base_url)));
    output::line(&format!(
        "  secret    {}",
        if provider.api_key_ref.is_empty() {
            "(tanpa auth)".to_string()
        } else {
            format!("{} (disimpan sebagai referensi)", provider.api_key_ref)
        }
    ));
    output::line(&format!("  timeout   {} ms", provider.timeout_ms));
    output::line("");
    output::line(&theme.dim(&format!(
        "Uji koneksi: velanawa provider test {}",
        provider.id
    )));
    Ok(0)
}

pub fn list(
    theme: &Theme,
    paths: &AppPaths,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let registry = load(&paths.config_dir)?;

    if json_output {
        output::json(&json!({
            "providers": registry.list(),
            "defaultModel": registry.config().default_model,
            "configFile": config_file(&paths.config_dir),
        }));
        return Ok(0);
    }

    if registry.list().is_empty() {
        output::line("Belum ada provider.");
        output::line(&theme.dim(
            "Tambahkan dengan: velanawa provider add <id> --protocol openai-chat --base-url <url> (--api-key-env <VAR> | --no-auth)",
        ));
        return Ok(0);
    }

    let default_provider = registry
        .config()
        .default_model
        .as_ref()
        .map(|selection| selection.provider_id.as_str());

    output::line(&theme.bold("Provider"));
    for provider in registry.list() {
        let status = if provider.enabled {
            theme.paint(Color::Success, "aktif")
        } else {
            theme.paint(Color::Muted, "nonaktif")
        };
        let is_default = default_provider == Some(provider.id.as_str());
        output::line(&format!(
            "  {:<16} {:<19} {status}{}",
            provider.id,
            provider.protocol.as_str(),
            if is_default {
                theme.paint(Color::Primary, "  default")
            } else {
                String::new()
            }
        ));
        output::line(&format!(
            "  {:<16} {}",
            "",
            theme.dim(&sanitize(&provider.base_url))
        ));
    }

    Ok(0)
}

pub fn inspect(
    theme: &Theme,
    paths: &AppPaths,
    id: &str,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let registry = load(&paths.config_dir)?;
    let provider = registry.get(id)?;

    if json_output {
        output::json(&json!({
            "provider": provider,
            "defaultModel": registry.config().default_model,
        }));
        return Ok(0);
    }

    output::line(&theme.bold(&format!("Provider {}", provider.id)));
    output::line(&format!("  nama        {}", sanitize(&provider.name)));
    output::line(&format!("  protokol    {}", provider.protocol.as_str()));
    output::line(&format!("  baseUrl     {}", sanitize(&provider.base_url)));
    output::line(&format!(
        "  secret ref  {}",
        if provider.api_key_ref.is_empty() {
            "(tanpa auth)".to_string()
        } else {
            provider.api_key_ref.clone()
        }
    ));
    output::line(&format!("  timeout     {} ms", provider.timeout_ms));
    output::line(&format!(
        "  aktif       {}",
        if provider.enabled { "ya" } else { "tidak" }
    ));
    output::line(&format!(
        "  http lokal  {}",
        if provider.allow_insecure_http {
            "diizinkan"
        } else {
            "tidak"
        }
    ));
    output::line(&format!(
        "  private net {}",
        if provider.allow_private_network {
            "diizinkan"
        } else {
            "tidak"
        }
    ));

    let header_names: Vec<&str> = provider.headers.keys().map(String::as_str).collect();
    output::line(&format!(
        "  header      {}",
        if header_names.is_empty() {
            "(tidak ada)".to_string()
        } else {
            header_names.join(", ")
        }
    ));

    output::line("  model");
    if provider.models.is_empty() {
        output::line(&theme.dim("    (belum ada; gunakan velanawa model use <provider>/<model>)"));
    } else {
        for model in &provider.models {
            let label = model
                .label
                .as_ref()
                .map(|label| format!(" - {}", sanitize(label)))
                .unwrap_or_default();
            output::line(&format!("    {}{label}", sanitize(&model.id)));
        }
    }

    Ok(0)
}

pub fn remove(
    theme: &Theme,
    paths: &AppPaths,
    id: &str,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let mut registry = load(&paths.config_dir)?;
    let provider = registry.remove(id)?;

    if json_output {
        output::json(&json!({ "removed": provider.id }));
        return Ok(0);
    }

    output::line(&theme.paint(
        Color::Success,
        &format!("Provider dihapus: {}", provider.id),
    ));
    Ok(0)
}

fn pick_model(
    registry: &Registry,
    provider: &ProviderConfig,
    explicit: Option<&str>,
) -> Result<String, crate::errors::VelanawaError> {
    if let Some(model) = explicit.filter(|model| !model.is_empty()) {
        return Ok(model.to_string());
    }

    if let Some(selection) = &registry.config().default_model {
        if selection.provider_id == provider.id {
            return Ok(selection.model_id.clone());
        }
    }

    if let Some(first) = provider.models.first() {
        return Ok(first.id.clone());
    }

    Err(crate::errors::VelanawaError::new(
        "ERR_PROVIDER_NO_MODEL",
        format!(
            "Tidak ada model untuk provider {}. Tentukan dengan --model atau jalankan velanawa model use {}/<model>.",
            provider.id, provider.id
        ),
    ))
}

async fn stream_adapter(
    provider: &ProviderConfig,
    request: &Request,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), ProviderError> {
    let context = AdapterContext::from_provider(provider)?;
    match Adapter::for_protocol(provider.protocol) {
        Adapter::OpenAi => openai::stream(request, &context, on_event).await,
        Adapter::Anthropic => anthropic::stream(request, &context, on_event).await,
    }
}

/// `provider test <id>`: satu permintaan kecil untuk membuktikan koneksi.
pub async fn test(
    theme: &Theme,
    paths: &AppPaths,
    id: &str,
    model: Option<&str>,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let registry = load(&paths.config_dir)?;
    let provider = registry.get(id)?;
    let model_id = pick_model(&registry, provider, model)?;

    let started = std::time::Instant::now();
    let mut text = String::new();
    let mut stop_reason: Option<&'static str> = None;
    let mut tool_calls = 0_u64;
    let mut input_tokens = None;
    let mut output_tokens = None;
    let mut failure: Option<ProviderError> = None;

    let mut request = Request::new(
        model_id.clone(),
        vec![Message::user("Balas dengan satu kata: ok")],
    );
    request.max_tokens = Some(32);

    let mut on_event = |event: Event| match event {
        Event::TextDelta { text: delta } => text.push_str(&delta),
        // Sama seperti Node: `provider test` hanya membuktikan koneksi, jadi
        // argumen tool yang rusak tidak mengubah hasil (agent loop F3 yang
        // menolak eksekusinya).
        Event::ToolCallEnd { .. } => tool_calls += 1,
        Event::Usage {
            input_tokens: input,
            output_tokens: output,
        } => {
            input_tokens = input;
            output_tokens = output;
        }
        Event::MessageEnd {
            stop_reason: reason,
        } => stop_reason = Some(reason.as_str()),
        _ => {}
    };

    if let Err(error) = stream_adapter(provider, &request, &mut on_event).await {
        failure = Some(error);
    }

    let latency = started.elapsed().as_millis() as u64;
    let text = truncate(text.trim(), 200);

    if json_output {
        let mut summary = json!({
            "providerId": provider.id,
            "model": model_id,
            "ok": failure.is_none(),
            "latencyMs": latency,
            "text": text,
            "toolCalls": tool_calls,
        });
        let object = summary.as_object_mut().expect("objek");
        if let Some(error) = &failure {
            object.insert("category".into(), json!(error.category.as_str()));
            object.insert("message".into(), json!(error.message));
        }
        if let Some(reason) = stop_reason {
            object.insert("stopReason".into(), json!(reason));
        }
        if input_tokens.is_some() || output_tokens.is_some() {
            object.insert(
                "usage".into(),
                json!({ "inputTokens": input_tokens, "outputTokens": output_tokens }),
            );
        }
        output::json(&summary);
        return Ok(i32::from(failure.is_some()));
    }

    if let Some(error) = failure {
        output::error_line(&format!(
            "{} {}: {}",
            theme.paint(Color::Error, "GAGAL"),
            error.category.as_str(),
            sanitize(&error.message)
        ));
        output::error_line(&theme.dim(&format!("  {}", error.category.describe())));
        return Ok(1);
    }

    output::line(&theme.paint(Color::Success, &format!("OK {} ({model_id})", provider.id)));
    output::line(&format!("  latensi   {latency} ms"));
    output::line(&format!(
        "  balasan   {}",
        if text.is_empty() {
            "(kosong)".to_string()
        } else {
            sanitize(&text)
        }
    ));
    if input_tokens.is_some() || output_tokens.is_some() {
        output::line(&format!(
            "  usage     {} masuk / {} keluar",
            input_tokens
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".into()),
            output_tokens
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".into()),
        ));
    }
    output::line(&format!(
        "  berhenti  {}",
        stop_reason.unwrap_or("tidak diketahui")
    ));
    Ok(0)
}

async fn discover_models(
    context: &AdapterContext,
    protocol: Protocol,
) -> Result<Option<Vec<ModelConfig>>, ProviderError> {
    match Adapter::for_protocol(protocol) {
        Adapter::OpenAi => openai::list_models(context).await,
        Adapter::Anthropic => anthropic::list_models(context).await,
    }
}

/// `provider models <id>`: discovery model dari endpoint.
pub async fn models(
    theme: &Theme,
    paths: &AppPaths,
    id: &str,
    save: bool,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let mut registry = load(&paths.config_dir)?;
    let provider = registry.get(id)?.clone();
    let context = AdapterContext::from_provider(&provider)?;

    let found = match discover_models(&context, provider.protocol).await {
        Ok(found) => found,
        Err(error) => {
            output::error_line(&format!(
                "{} {}: {}",
                theme.paint(Color::Error, "GAGAL"),
                error.category.as_str(),
                sanitize(&error.message)
            ));
            return Ok(1);
        }
    };

    let Some(found) = found else {
        if json_output {
            output::json(&json!({
                "providerId": provider.id,
                "models": [],
                "supported": false,
            }));
        } else {
            output::line(&format!(
                "Endpoint {} tidak menyediakan daftar model.",
                provider.id
            ));
            output::line(&theme.dim(&format!(
                "Gunakan model id manual: velanawa model use {}/<model>",
                provider.id
            )));
        }
        return Ok(0);
    };

    if save {
        for model in &found {
            registry.add_model(&provider.id, model.clone())?;
        }
    }

    if json_output {
        output::json(&json!({
            "providerId": provider.id,
            "models": found,
            "supported": true,
            "saved": save,
        }));
        return Ok(0);
    }

    if found.is_empty() {
        output::line("Endpoint tidak mengembalikan model.");
        return Ok(0);
    }

    output::line(&theme.bold(&format!("Model {} ({})", provider.id, found.len())));
    for model in &found {
        let label = model
            .label
            .as_ref()
            .map(|label| format!("  {}", theme.dim(&sanitize(label))))
            .unwrap_or_default();
        output::line(&format!("  {}{label}", sanitize(&model.id)));
    }

    if save {
        output::line(&theme.paint(Color::Success, "Model disimpan ke konfigurasi."));
    } else {
        output::line(&theme.dim("Simpan ke konfigurasi dengan --save."));
    }

    Ok(0)
}

fn parse_selector(selector: &str) -> Result<(String, String), crate::errors::VelanawaError> {
    let invalid = || {
        crate::errors::VelanawaError::new(
            "ERR_MODEL_SELECTOR_INVALID",
            "Format model harus <provider>/<model>.",
        )
    };

    let separator = selector.find('/').ok_or_else(invalid)?;
    if separator == 0 || separator == selector.len() - 1 {
        return Err(invalid());
    }

    Ok((
        selector[..separator].to_string(),
        selector[separator + 1..].to_string(),
    ))
}

/// `model use <provider>/<model>`.
pub fn model_use(
    theme: &Theme,
    paths: &AppPaths,
    selector: &str,
    label: Option<&str>,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let (provider_id, model_id) = parse_selector(selector)?;
    let mut registry = load(&paths.config_dir)?;
    // Pastikan provider ada sebelum menulis model (pesan error sama dengan Node).
    registry.get(&provider_id)?;

    registry.add_model(
        &provider_id,
        ModelConfig {
            id: model_id.clone(),
            label: label.map(str::to_string),
            context_window: None,
            max_output_tokens: None,
            capabilities: None,
        },
    )?;
    registry.set_default_model(&provider_id, &model_id)?;
    let provider = registry.get(&provider_id)?.clone();

    if json_output {
        output::json(&json!({
            "defaultModel": { "providerId": provider_id, "modelId": model_id },
            "provider": provider,
        }));
        return Ok(0);
    }

    let _ = provider;
    output::line(&theme.paint(
        Color::Success,
        &format!("Model default: {provider_id}/{model_id}"),
    ));
    Ok(0)
}

/// `model list [--provider <id>]`.
pub fn model_list(
    theme: &Theme,
    paths: &AppPaths,
    provider_filter: Option<&str>,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let registry = load(&paths.config_dir)?;
    let default = registry.config().default_model.clone();

    let providers: Vec<ProviderConfig> = match provider_filter {
        Some(id) => vec![registry.get(id)?.clone()],
        None => registry.list().to_vec(),
    };

    if json_output {
        let list: Vec<Value> = providers
            .iter()
            .map(|provider| json!({ "providerId": provider.id, "models": provider.models }))
            .collect();
        output::json(&json!({ "defaultModel": default, "providers": list }));
        return Ok(0);
    }

    if providers.is_empty() {
        output::line("Belum ada provider.");
        return Ok(0);
    }

    for provider in &providers {
        output::line(&theme.bold(&format!("Model {}", provider.id)));
        if provider.models.is_empty() {
            output::line(&theme.dim("  (belum ada model)"));
            continue;
        }

        for model in &provider.models {
            let is_default = default.as_ref().is_some_and(|selection| {
                selection.provider_id == provider.id && selection.model_id == model.id
            });
            output::line(&format!(
                "  {}{}",
                sanitize(&model.id),
                if is_default {
                    theme.paint(Color::Primary, "  default")
                } else {
                    String::new()
                }
            ));
        }
    }

    Ok(0)
}

pub fn fallback_add(
    theme: &Theme,
    paths: &AppPaths,
    selector: &str,
    priority: Option<u32>,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let (provider_id, model_id) = parse_selector(selector)?;
    let mut registry = load(&paths.config_dir)?;
    let current = registry.fallback();
    let priority = priority.unwrap_or(current.len() as u32 + 1);

    let mut entries: Vec<_> = current
        .into_iter()
        .filter(|entry| entry.provider_id != provider_id || entry.model_id != model_id)
        .collect();
    entries.push(crate::config::FallbackEntry {
        provider_id: provider_id.clone(),
        model_id: model_id.clone(),
        priority,
    });

    let entries = registry.set_fallback(entries)?;

    if json_output {
        output::json(&json!({ "fallback": entries }));
        return Ok(0);
    }

    output::line(&theme.paint(
        Color::Success,
        &format!("Fallback ditambahkan: {provider_id}/{model_id} (prioritas {priority})"),
    ));
    Ok(0)
}

pub fn fallback_list(
    theme: &Theme,
    paths: &AppPaths,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let registry = load(&paths.config_dir)?;
    let entries = registry.fallback();

    if json_output {
        output::json(&json!({ "fallback": entries }));
        return Ok(0);
    }

    if entries.is_empty() {
        output::line("Belum ada fallback.");
        output::line(&theme.dim("Tambahkan: velanawa model fallback add <provider>/<model>"));
        return Ok(0);
    }

    output::line(&theme.bold("Fallback"));
    for entry in &entries {
        output::line(&format!(
            "  {}. {}/{}",
            entry.priority,
            sanitize(&entry.provider_id),
            sanitize(&entry.model_id)
        ));
    }

    Ok(0)
}

pub fn fallback_remove(
    theme: &Theme,
    paths: &AppPaths,
    selector: &str,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let (provider_id, model_id) = parse_selector(selector)?;
    let mut registry = load(&paths.config_dir)?;

    let remaining: Vec<_> = registry
        .fallback()
        .into_iter()
        .filter(|entry| entry.provider_id != provider_id || entry.model_id != model_id)
        .enumerate()
        .map(|(index, entry)| crate::config::FallbackEntry {
            provider_id: entry.provider_id,
            model_id: entry.model_id,
            priority: index as u32 + 1,
        })
        .collect();

    let remaining = registry.set_fallback(remaining)?;

    if json_output {
        output::json(&json!({
            "removed": format!("{provider_id}/{model_id}"),
            "fallback": remaining,
        }));
        return Ok(0);
    }

    output::line(&theme.paint(
        Color::Success,
        &format!("Fallback dihapus: {provider_id}/{model_id}"),
    ));
    Ok(0)
}

pub fn fallback_clear(
    theme: &Theme,
    paths: &AppPaths,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    let mut registry = load(&paths.config_dir)?;
    registry.set_fallback(Vec::new())?;

    if json_output {
        output::json(&json!({ "cleared": true }));
        return Ok(0);
    }

    output::line(&theme.paint(Color::Success, "Semua fallback dihapus."));
    Ok(0)
}

/// Dispatcher `provider <sub>`.
pub async fn run_provider(
    theme: &Theme,
    paths: &AppPaths,
    command: crate::ProviderCommand,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    use crate::ProviderCommand as P;

    match command {
        P::Add {
            id,
            protocol,
            base_url,
            api_key_env,
            no_auth,
            name,
            timeout,
            header,
            model,
            allow_insecure_http,
            allow_private_network,
        } => add(
            theme,
            paths,
            &id,
            &AddOptions {
                protocol,
                base_url,
                api_key_env,
                no_auth,
                name,
                timeout,
                headers: header,
                models: model,
                allow_insecure_http,
                allow_private_network,
            },
            json_output,
        ),
        P::List => list(theme, paths, json_output),
        P::Inspect { id } => inspect(theme, paths, &id, json_output),
        P::Test { id, model } => test(theme, paths, &id, model.as_deref(), json_output).await,
        P::Models { id, save } => models(theme, paths, &id, save, json_output).await,
        P::Remove { id } => remove(theme, paths, &id, json_output),
    }
}

/// Dispatcher `model <sub>`.
pub async fn run_model(
    theme: &Theme,
    paths: &AppPaths,
    command: crate::ModelCommand,
    json_output: bool,
) -> Result<i32, crate::errors::VelanawaError> {
    use crate::{FallbackCommand as F, ModelCommand as M};

    match command {
        M::Use { selector, label } => {
            model_use(theme, paths, &selector, label.as_deref(), json_output)
        }
        M::List { provider } => model_list(theme, paths, provider.as_deref(), json_output),
        M::Fallback { command } => match command {
            F::Add { selector, priority } => {
                fallback_add(theme, paths, &selector, priority, json_output)
            }
            F::Remove { selector } => fallback_remove(theme, paths, &selector, json_output),
            F::List => fallback_list(theme, paths, json_output),
            F::Clear => fallback_clear(theme, paths, json_output),
        },
    }
}

/// Daftar preset untuk `/connect` (F6) dan pesan bantuan.
#[allow(dead_code)]
pub fn preset_names() -> Vec<&'static str> {
    presets::PRESETS.iter().map(|preset| preset.id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selector_wajib_dua_bagian() {
        assert_eq!(
            parse_selector("lokal/model-a").unwrap(),
            ("lokal".to_string(), "model-a".to_string())
        );
        assert!(parse_selector("tanpa-slash").is_err());
        assert!(parse_selector("/model").is_err());
        assert!(parse_selector("lokal/").is_err());
    }

    #[test]
    fn header_wajib_titik_dua() {
        assert_eq!(
            parse_header("X-Judul: uji").unwrap(),
            ("X-Judul".to_string(), "uji".to_string())
        );
        assert!(parse_header("tanpa-titik-dua").is_err());
        assert!(parse_header(": nilai").is_err());
    }

    #[test]
    fn secret_ref_butuh_flag() {
        let mut options = AddOptions::default();
        assert_eq!(
            secret_ref(&options).unwrap_err().code,
            "ERR_PROVIDER_FLAGS_MISSING"
        );

        options.no_auth = true;
        assert_eq!(secret_ref(&options).unwrap(), "");

        options.api_key_env = Some("KUNCI".into());
        assert_eq!(secret_ref(&options).unwrap(), "env:KUNCI");
    }

    #[test]
    fn timeout_default_dan_validasi() {
        assert_eq!(parse_timeout(None).unwrap(), 30_000);
        assert_eq!(parse_timeout(Some("45000")).unwrap(), 45_000);
        assert_eq!(
            parse_timeout(Some("abc")).unwrap_err().code,
            "ERR_PROVIDER_TIMEOUT_INVALID"
        );
    }
}
