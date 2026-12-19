// © 2026 Velanawa · Dibuat oleh Xavier · MIT License · VLNW-XVR-20261214

//! Registry provider/model di atas satu file konfigurasi.
//!
//! Paritas dengan `src/provider/registry.ts`. Setiap mutasi memvalidasi dulu
//! lalu menulis atomik; validasi gagal tidak mengubah file yang sudah ada.

use crate::config::{AppConfig, DefaultModel, FallbackEntry, ModelConfig, ProviderConfig};
use crate::config_store::ConfigStore;
use crate::errors::{Result, VelanawaError};
use crate::provider::errors::{Category, ProviderError};

pub struct Registry {
    store: ConfigStore,
    config: AppConfig,
}

impl Registry {
    pub fn load(store: ConfigStore) -> Result<Self> {
        let config = store.load()?;
        Ok(Self { store, config })
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn list(&self) -> &[ProviderConfig] {
        &self.config.providers
    }

    pub fn find(&self, id: &str) -> Option<&ProviderConfig> {
        self.config
            .providers
            .iter()
            .find(|provider| provider.id == id)
    }

    pub fn get(&self, id: &str) -> Result<&ProviderConfig> {
        self.find(id).ok_or_else(|| {
            ProviderError::new(
                Category::NotFound,
                format!("Provider tidak ditemukan: {id}"),
            )
            .into()
        })
    }

    fn persist(&mut self, config: AppConfig) -> Result<()> {
        self.store.save(&config)?;
        self.config = config;
        Ok(())
    }

    pub fn add(&mut self, provider: ProviderConfig) -> Result<ProviderConfig> {
        if self.find(&provider.id).is_some() {
            return Err(VelanawaError::new(
                "ERR_PROVIDER_DUPLICATE_ID",
                format!("Provider dengan id \"{}\" sudah ada.", provider.id),
            ));
        }

        // Validasi satu provider (tanpa awalan `providers.N`, sama seperti
        // `parseProviderConfig` versi Node) sebelum menyentuh file.
        let issues = crate::config::validate_provider_config(&provider);
        if !issues.is_empty() {
            return Err(VelanawaError::new(
                "ERR_PROVIDER_CONFIG_INVALID",
                format!("Konfigurasi tidak valid: {}", issues.join("; ")),
            ));
        }

        let mut config = self.config.clone();
        config.providers.push(provider.clone());
        self.persist(config)?;
        Ok(provider)
    }

    pub fn remove(&mut self, id: &str) -> Result<ProviderConfig> {
        let provider = self.get(id)?.clone();
        let mut config = self.config.clone();

        config.providers.retain(|entry| entry.id != id);

        // Default model dan fallback yang menunjuk provider ini ikut dibersihkan
        // agar config tetap valid.
        if config
            .default_model
            .as_ref()
            .is_some_and(|selection| selection.provider_id == id)
        {
            config.default_model = None;
        }
        config
            .routing
            .fallback
            .retain(|entry| entry.provider_id != id);

        self.persist(config)?;
        Ok(provider)
    }

    /// Menambahkan model ke provider; id yang sudah ada tidak diduplikasi.
    pub fn add_model(&mut self, provider_id: &str, model: ModelConfig) -> Result<()> {
        let provider = self.get(provider_id)?;
        if provider.models.iter().any(|entry| entry.id == model.id) {
            return Ok(());
        }

        let mut config = self.config.clone();
        for entry in &mut config.providers {
            if entry.id == provider_id {
                entry.models.push(model.clone());
            }
        }

        self.persist(config)
    }

    pub fn set_default_model(&mut self, provider_id: &str, model_id: &str) -> Result<()> {
        self.get(provider_id)?;

        if model_id.trim().is_empty() {
            return Err(VelanawaError::new(
                "ERR_MODEL_ID_EMPTY",
                "model id tidak boleh kosong.",
            ));
        }

        self.add_model(
            provider_id,
            ModelConfig {
                id: model_id.to_string(),
                label: None,
                context_window: None,
                max_output_tokens: None,
                capabilities: None,
            },
        )?;

        let mut config = self.config.clone();
        config.default_model = Some(DefaultModel {
            provider_id: provider_id.to_string(),
            model_id: model_id.to_string(),
        });
        self.persist(config)
    }

    /// Fallback terurut sesuai `priority`.
    pub fn fallback(&self) -> Vec<FallbackEntry> {
        let mut entries = self.config.routing.fallback.clone();
        entries.sort_by_key(|entry| entry.priority);
        entries
    }

    /// Menimpa seluruh daftar fallback; model yang belum terdaftar ditambahkan.
    pub fn set_fallback(&mut self, entries: Vec<FallbackEntry>) -> Result<Vec<FallbackEntry>> {
        for entry in &entries {
            let provider = self.find(&entry.provider_id).ok_or_else(|| {
                ProviderError::new(
                    Category::NotFound,
                    format!("Provider fallback tidak ditemukan: {}", entry.provider_id),
                )
            })?;

            if !provider
                .models
                .iter()
                .any(|model| model.id == entry.model_id)
            {
                let model_id = entry.model_id.clone();
                self.add_model(
                    &entry.provider_id,
                    ModelConfig {
                        id: model_id,
                        label: None,
                        context_window: None,
                        max_output_tokens: None,
                        capabilities: None,
                    },
                )?;
            }
        }

        let normalized: Vec<FallbackEntry> = entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| FallbackEntry {
                provider_id: entry.provider_id,
                model_id: entry.model_id,
                priority: if entry.priority == 0 {
                    index as u32 + 1
                } else {
                    entry.priority
                },
            })
            .collect();

        let mut config = self.config.clone();
        config.routing.fallback = normalized.clone();
        self.persist(config)?;
        Ok(normalized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Protocol;

    fn temp_store(name: &str) -> ConfigStore {
        let dir = std::env::temp_dir().join(format!(
            "vlnw-reg-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        ConfigStore::new(dir)
    }

    fn provider(id: &str) -> ProviderConfig {
        ProviderConfig {
            id: id.into(),
            name: id.into(),
            protocol: Protocol::OpenAiChat,
            base_url: "https://api.contoh.com/v1".into(),
            api_key_ref: "env:KUNCI".into(),
            headers: Default::default(),
            timeout_ms: 30_000,
            models: vec![ModelConfig {
                id: "model-a".into(),
                label: None,
                context_window: None,
                max_output_tokens: None,
                capabilities: None,
            }],
            enabled: true,
            allow_insecure_http: false,
            allow_private_network: false,
        }
    }

    #[test]
    fn tambah_dan_duplikat_ditolak() {
        let store = temp_store("tambah");
        let mut registry = Registry::load(store).unwrap();
        registry.add(provider("lokal")).unwrap();
        assert_eq!(registry.list().len(), 1);

        let error = registry.add(provider("lokal")).unwrap_err();
        assert_eq!(error.code, "ERR_PROVIDER_DUPLICATE_ID");
        let _ = std::fs::remove_dir_all(&registry.store.config_dir);
    }

    #[test]
    fn hapus_membersihkan_default_dan_fallback() {
        let store = temp_store("hapus");
        let mut registry = Registry::load(store).unwrap();
        registry.add(provider("lokal")).unwrap();
        registry.set_default_model("lokal", "model-a").unwrap();
        registry
            .set_fallback(vec![FallbackEntry {
                provider_id: "lokal".into(),
                model_id: "model-a".into(),
                priority: 1,
            }])
            .unwrap();

        registry.remove("lokal").unwrap();
        assert!(registry.list().is_empty());
        assert!(registry.config().default_model.is_none());
        assert!(registry.fallback().is_empty());
        let _ = std::fs::remove_dir_all(&registry.store.config_dir);
    }

    #[test]
    fn fallback_menambah_model_yang_hilang() {
        let store = temp_store("fallback");
        let mut registry = Registry::load(store).unwrap();
        registry.add(provider("lokal")).unwrap();

        let entries = registry
            .set_fallback(vec![FallbackEntry {
                provider_id: "lokal".into(),
                model_id: "model-b".into(),
                priority: 0,
            }])
            .unwrap();

        assert_eq!(entries[0].priority, 1);
        assert!(registry
            .get("lokal")
            .unwrap()
            .models
            .iter()
            .any(|model| model.id == "model-b"));
        let _ = std::fs::remove_dir_all(&registry.store.config_dir);
    }

    #[test]
    fn fallback_ke_provider_tidak_dikenal_ditolak() {
        let store = temp_store("fallback-hilang");
        let mut registry = Registry::load(store).unwrap();
        let error = registry
            .set_fallback(vec![FallbackEntry {
                provider_id: "tidak-ada".into(),
                model_id: "m".into(),
                priority: 1,
            }])
            .unwrap_err();
        assert_eq!(error.code, "ERR_PROVIDER_NOT_FOUND");
        let _ = std::fs::remove_dir_all(&registry.store.config_dir);
    }
}
