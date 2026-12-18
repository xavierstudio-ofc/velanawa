// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import type { Protocol } from './types.js';

/**
 * Endpoint yang sudah dikenal, dipakai `/connect` agar pengguna tidak perlu
 * mengetik base URL dan nama variabel environment.
 *
 * Preset hanya menyimpan endpoint, bukan model: model tetap diambil dari
 * endpoint nyata (`/models`) agar tidak ada id yang dikarang.
 */
export interface Preset {
  readonly id: string;
  readonly name: string;
  readonly protocol: Protocol;
  readonly baseUrl: string;
  /** Nama variabel environment; string kosong berarti endpoint tanpa auth. */
  readonly env: string;
  readonly allowInsecureHttp?: boolean;
  readonly allowPrivateNetwork?: boolean;
}

export const PRESETS: readonly Preset[] = [
  {
    id: 'deepseek',
    name: 'DeepSeek',
    protocol: 'openai-chat',
    baseUrl: 'https://api.deepseek.com/v1',
    env: 'DEEPSEEK_API_KEY',
  },
  {
    id: 'claude',
    name: 'Claude (Anthropic)',
    protocol: 'anthropic-messages',
    baseUrl: 'https://api.anthropic.com/v1',
    env: 'ANTHROPIC_API_KEY',
  },
  {
    id: 'openai',
    name: 'OpenAI',
    protocol: 'openai-chat',
    baseUrl: 'https://api.openai.com/v1',
    env: 'OPENAI_API_KEY',
  },
  {
    id: '9router',
    name: '9Router (gateway lokal)',
    protocol: 'openai-chat',
    baseUrl: 'http://localhost:20128/v1',
    env: 'NINE_ROUTER_API_KEY',
    allowInsecureHttp: true,
  },
  {
    id: 'openrouter',
    name: 'OpenRouter',
    protocol: 'openai-chat',
    baseUrl: 'https://openrouter.ai/api/v1',
    env: 'OPENROUTER_API_KEY',
  },
  {
    id: 'groq',
    name: 'Groq',
    protocol: 'openai-chat',
    baseUrl: 'https://api.groq.com/openai/v1',
    env: 'GROQ_API_KEY',
  },
  {
    id: 'mistral',
    name: 'Mistral',
    protocol: 'openai-chat',
    baseUrl: 'https://api.mistral.ai/v1',
    env: 'MISTRAL_API_KEY',
  },
  {
    id: 'xai',
    name: 'xAI',
    protocol: 'openai-chat',
    baseUrl: 'https://api.x.ai/v1',
    env: 'XAI_API_KEY',
  },
  {
    id: 'gemini',
    name: 'Gemini (OpenAI-compatible)',
    protocol: 'openai-chat',
    baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai',
    env: 'GEMINI_API_KEY',
  },
  {
    id: 'ollama',
    name: 'Ollama (lokal, tanpa auth)',
    protocol: 'openai-chat',
    baseUrl: 'http://127.0.0.1:11434/v1',
    env: '',
    allowInsecureHttp: true,
  },
  {
    id: 'lmstudio',
    name: 'LM Studio (lokal, tanpa auth)',
    protocol: 'openai-chat',
    baseUrl: 'http://127.0.0.1:1234/v1',
    env: '',
    allowInsecureHttp: true,
  },
];

export function findPreset(id: string): Preset | undefined {
  const key = id.trim().toLowerCase();
  return PRESETS.find((preset) => preset.id === key);
}
