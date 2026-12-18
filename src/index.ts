// © 2026 Velanawa · Dibuat oleh Xavier · All Rights Reserved · VLNW-XVR-20261214

/**
 * Entry point library Velanawa.
 *
 * Mengekspor fondasi bersama, konfigurasi, provider core, agent runtime, dan
 * tool filesystem yang sudah diuji. Lapisan CLI memakai modul yang sama lewat
 * `src/cli/`.
 */
export {
  COPYRIGHT_NOTICE,
  COPYRIGHT_YEAR,
  EXECUTABLE_NAME,
  LICENSE_ID,
  OWNER_NAME,
  PRODUCT_NAME,
  sourceHeader,
  versionBanner,
  versionLine,
} from './shared/identity.js';

export { VERSION } from './shared/version.js';

export { isVelanawaError, toError, VelanawaError } from './shared/errors.js';
export type { VelanawaErrorOptions } from './shared/errors.js';

export { isNodeVersionSupported, MIN_NODE_MAJOR, parseNodeMajor } from './shared/runtime.js';

export {
  APP_DIR_NAME,
  PATH_OVERRIDES,
  POSIX_APP_DIR_NAME,
  resolveAppPaths,
} from './config/paths.js';
export type { AppPaths, PathEnvironment } from './config/paths.js';

export { CONFIG_FILE_NAME, ConfigStore } from './config/store.js';

export { createAdapter } from './provider/adapters/index.js';
export { AnthropicMessagesAdapter, OpenAiChatAdapter } from './provider/adapters/index.js';
export { adapterFor, prepareContext } from './provider/client.js';
export {
  classifyStatus,
  describeCategory,
  isRetryableCategory,
  ProviderError,
  PROVIDER_ERROR_CATEGORIES,
} from './provider/errors.js';
export type { ProviderErrorCategory, ProviderErrorOptions } from './provider/errors.js';
export {
  describeCandidate,
  fallbackBackoffMs,
  isFallbackEligible,
  orderFallbackCandidates,
  RateLimitCooldown,
} from './provider/routing.js';
export { Redactor, redact, truncate } from './provider/redact.js';
export { ProviderRegistry } from './provider/registry.js';
export { parseAppConfig, parseProviderConfig, validateAppConfig } from './provider/schema.js';
export { envSecretRef, parseSecretRef, resolveSecret } from './provider/secret.js';
export {
  CONFIG_SCHEMA_VERSION,
  DEFAULT_CONFIG,
  DEFAULT_RATE_LIMIT_COOLDOWN_MS,
  PROTOCOLS,
} from './provider/types.js';
export type {
  AdapterContext,
  AppConfig,
  DefaultModel,
  FallbackEntry,
  MessageRole,
  ModelConfig,
  NormalizedEvent,
  NormalizedMessage,
  NormalizedRequest,
  NormalizedTool,
  NormalizedToolCall,
  Protocol,
  ProviderAdapter,
  ProviderConfig,
  RoutingConfig,
  StopReason,
} from './provider/types.js';
export {
  assertAddressesAllowed,
  assertHostAllowed,
  isLoopbackHost,
  isMetadataAddress,
  isPrivateAddress,
  joinEndpoint,
  validateBaseUrl,
  validateRedirectUrl,
} from './provider/url-policy.js';
export type { UrlPolicyOptions } from './provider/url-policy.js';

export { ToolCoordinator } from './agent/coordinator.js';
export type { ToolCoordinatorOptions } from './agent/coordinator.js';
export { AGENT_POLICY, runAgent } from './agent/loop.js';
export type { AgentRunOptions } from './agent/loop.js';
export {
  buildCompactionSummary,
  compactMessages,
  compactSession,
  estimateTokens,
  isCompactionSummary,
  shouldCompact,
  SUMMARY_MARKER,
} from './agent/compaction.js';
export {
  createSubagentTool,
  DEFAULT_SUBAGENT_LIMITS,
  restrictToolsForProfile,
  runSubagent,
  subagentProfile,
  SUBAGENT_OUTPUT_SCHEMA,
  SUBAGENT_PROFILES,
  SUBAGENT_TOOL_NAME,
} from './agent/subagent.js';
export type {
  SubagentHost,
  SubagentLimits,
  SubagentProfile,
  SubagentRunInput,
  SubagentRunOutcome,
} from './agent/subagent.js';
export {
  buildSystemPrompt,
  loadProjectInstructions,
  PROJECT_INSTRUCTIONS_FILE,
} from './agent/context.js';
export type { SkillPromptEntry } from './agent/context.js';
export { DEFAULT_POLICY, PolicyEngine } from './agent/policy.js';
export { backoffDelay, delay, retryWithBackoff } from './agent/retry.js';
export type { RetryOptions } from './agent/retry.js';
export { parseAgentBudget } from './agent/schema.js';
export { SessionLog } from './agent/session.js';
export { SessionStore } from './agent/session-store.js';
export type {
  SessionEvent,
  SessionEventInput,
  SessionLogOptions,
  SessionMeta,
  SessionRecord,
} from './agent/session.js';
export type { SessionListEntry, SessionStoreOptions } from './agent/session-store.js';
export { parseToolCallArguments, validateToolInput } from './agent/tool-call.js';
export { ToolRegistry } from './agent/tools.js';
export { DEFAULT_AGENT_BUDGET, TOOL_PERMISSIONS } from './agent/types.js';
export type {
  AgentBudget,
  AgentEvent,
  AgentStopReason,
  AgentToolSchema,
  ApprovalHandler,
  ApprovalRequest,
  PolicyAction,
  PolicyDecision,
  ToolCallRequest,
  ToolDefinition,
  ToolErrorInfo,
  ToolExecutionContext,
  ToolExecutionOutcome,
  ToolFailureCode,
  ToolPermission,
  ToolResult,
} from './agent/types.js';

export { truncateUtf8, truncateUtf8Bytes } from './shared/bytes.js';
export type { TruncatedBuffer, TruncatedText } from './shared/bytes.js';

export { BackupError, BackupStore } from './tools/backup.js';
export { createUnifiedDiff } from './tools/diff.js';
export type { DiffOptions, DiffResult } from './tools/diff.js';
export { createGitTools, DEFAULT_GIT_LIMITS, registerGitTools } from './tools/git.js';
export type { GitLimits, GitToolOptions } from './tools/git.js';
export {
  createPlannerTools,
  DEFAULT_PLANNER_LIMITS,
  Planner,
  PlannerError,
  registerPlannerTools,
  TASK_STATUSES,
} from './tools/planner.js';
export type {
  CreatePlanInput,
  Plan,
  PlannerLimits,
  PlannerToolOptions,
  PlanTask,
  RecordVerificationInput,
  TaskStatus,
  UpdateTaskInput,
  VerificationRecord,
} from './tools/planner.js';
export { runProcess } from './tools/process-runner.js';
export type { ProcessRunnerOptions, ProcessRunnerResult } from './tools/process-runner.js';
export {
  createFilesystemTools,
  DEFAULT_FILESYSTEM_LIMITS,
  registerFilesystemTools,
} from './tools/filesystem.js';
export type { FilesystemLimits, FilesystemToolOptions } from './tools/filesystem.js';
export {
  assertInside,
  isSensitivePath,
  normalizeRelativePath,
  PathSafetyError,
  Workspace,
} from './tools/workspace.js';
export type { PathKind, PathMode, ResolvedTarget } from './tools/workspace.js';

export {
  DEFAULT_SKILL_LIMITS,
  discoverSkills,
  parseSkillDocument,
  PROJECT_SKILLS_DIRECTORY,
  SKILL_FILE_NAME,
  SKILL_NAME_PATTERN,
  SKILL_REFERENCES_DIRECTORY,
  SKILL_TOOL_NAME_PATTERN,
  SKILL_VERSION_PATTERN,
  SkillError,
  trustForSource,
} from './skills/skills.js';
export type {
  DiscoverSkillsOptions,
  ParseSkillOptions,
  Skill,
  SkillDiagnostic,
  SkillDiscovery,
  SkillLimits,
  SkillReference,
  SkillSource,
  SkillTrust,
} from './skills/skills.js';

export { buildMcpServerEnv, McpStdioClient } from './mcp/client.js';
export type { BuildMcpEnvResult, McpStdioClientOptions } from './mcp/client.js';
export { describeMcpServerLine, describeMcpSource, McpManager } from './mcp/manager.js';
export type {
  McpConnectedTool,
  McpConnectionSummary,
  McpManagerOptions,
  McpNotice,
} from './mcp/manager.js';
export {
  formatToolCallResult,
  mcpToolName,
  parseDiscoveredTool,
  parseInitializeResult,
  parseToolsListPage,
  sanitizeToolInputSchema,
  serverSupportsTools,
} from './mcp/protocol.js';
export type { McpToolsListPage } from './mcp/protocol.js';
export {
  MCP_MAX_ARGS,
  MCP_MAX_ARG_LENGTH,
  MCP_MAX_ENV_ENTRIES,
  MCP_MAX_SERVERS,
  MCP_MAX_TIMEOUT_MS,
  MCP_MIN_TIMEOUT_MS,
  parseMcpConfig,
  parseMcpServerConfig,
  SUPPORTED_MCP_PROTOCOL_VERSION,
  validateMcpConfig,
} from './mcp/schema.js';
export { McpConfigStore } from './mcp/store.js';
export { buildMcpToolName, createMcpToolDefinition, registerMcpTools } from './mcp/tools.js';
export type { McpToolRegistration, RegisteredMcpTool, SkippedMcpTool } from './mcp/tools.js';
export {
  DEFAULT_MCP_CONFIG,
  DEFAULT_MCP_TIMEOUT_MS,
  MCP_CLIENT_INFO,
  MCP_CONFIG_FILE_NAME,
  MCP_CONFIG_SCHEMA_VERSION,
  MCP_PROTOCOL_VERSION,
  MCP_SERVER_PERMISSIONS,
  MCP_TRANSPORTS,
  McpError,
} from './mcp/types.js';
export type {
  McpConfig,
  McpDiscoveredTool,
  McpErrorOptions,
  McpInitializeResult,
  McpRejectedTool,
  McpServerConfig,
  McpServerInfo,
  McpServerPermission,
  McpToolCallOutcome,
  McpToolDiscovery,
  McpTransport,
} from './mcp/types.js';
