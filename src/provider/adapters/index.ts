// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

import { AnthropicMessagesAdapter } from './anthropic.js';
import type { Protocol, ProviderAdapter } from '../types.js';
import { OpenAiChatAdapter } from './openai.js';

/** Membuat adapter sesuai protokol provider. */
export function createAdapter(protocol: Protocol): ProviderAdapter {
  switch (protocol) {
    case 'openai-chat':
      return new OpenAiChatAdapter();
    case 'anthropic-messages':
      return new AnthropicMessagesAdapter();
  }
}

export { AnthropicMessagesAdapter, OpenAiChatAdapter };
