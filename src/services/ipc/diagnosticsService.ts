import type {
  DiagnosticLevel,
  FrontendDiagnosticComponent,
  ReportFrontendDiagnosticRequest,
  ReportFrontendDiagnosticResponse,
} from '../../types/ipc';
import { isReportFrontendDiagnosticResponse } from '../../types/ipc';
import { invokeCommand } from './invoke';

const MAX_SANITIZED_LENGTH = 1024;
const MAX_RAW_LENGTH = 4096;
const MAX_OPERATION_LENGTH = 96;
const RATE_LIMIT_EVENTS = 20;
const RATE_LIMIT_WINDOW_MS = 60_000;

const ALLOWED_ERROR_CODES: readonly string[] = [
  'INTERNAL_ERROR',
  'VALIDATION_ERROR',
  'DB_CLOSED',
  'DB_TIMEOUT',
  'DB_INIT_FAILED',
  'DB_IO_ERROR',
  'DB_ERROR',
  'DB_QUEUE_FULL',
  'DB_SHUTTING_DOWN',
  'DB_SHUTDOWN_FAILED',
  'DB_WORKER_UNAVAILABLE',
  'DB_SCHEMA_TOO_NEW',
  'DB_MIGRATION_STATE_CORRUPT',
  'DB_MIGRATION_FAILED',
  'DB_CORRUPT',
  'DB_BACKUP_FAILED',
  'DB_RECOVERY_REQUIRED',
  'DB_FIRST_RUN_BLOCKED',
  'DB_UNSUPPORTED_LAYOUT',
  'DIAGNOSTIC_RATE_LIMITED',
  'FRONTEND_RENDER_ERROR',
  'FRONTEND_UNHANDLED_ERROR',
  'FRONTEND_EVENT_ERROR',
  'FRONTEND_UNKNOWN',
  'GIT_REPOSITORY_NOT_FOUND',
  'GIT_REPOSITORY_INVALID',
  'GIT_EXECUTABLE_NOT_FOUND',
  'GIT_EXECUTION_FAILED',
  'GIT_TIMEOUT',
  'GIT_CANCELLED',
  'GIT_OUTPUT_INVALID',
  'GIT_UNSUPPORTED_ENCODING',
  'GIT_PATH_INVALID',
  'GIT_DIFF_TOO_LARGE',
  'GIT_FILE_TOO_LARGE',
  'OPERATION_NOT_FOUND',
  'OPERATION_ALREADY_FINISHED',
  'TOO_MANY_OPERATIONS',
];

export interface FrontendDiagnosticInput {
  level: DiagnosticLevel;
  component: FrontendDiagnosticComponent;
  operation: string;
  message: string;
  errorCode?: string;
}

const SENSITIVE_KEY_FRAGMENTS = [
  'token',
  'password',
  'passwd',
  'secret',
  'api_key',
  'apikey',
  'authorization',
  'cookie',
  'credential',
] as const;
const SENSITIVE_HEADER_KEYS = new Set([
  'authorization',
  'proxy-authorization',
  'cookie',
  'set-cookie',
]);
const GITHUB_TOKEN_PREFIXES = [
  'ghp_',
  'github_pat_',
  'gho_',
  'ghu_',
  'ghs_',
  'ghr_',
] as const;
const DELIMITED_PATH_CLOSERS: Record<string, string> = {
  '"': '"',
  "'": "'",
  '(': ')',
  '[': ']',
  '{': '}',
};

function isKeyChar(ch: string): boolean {
  return /^[A-Za-z0-9_.-]$/.test(ch);
}

function keyEnd(chars: readonly string[], start: number): number | null {
  if (start >= chars.length || !isKeyChar(chars[start] ?? '')) {
    return null;
  }
  let end = start + 1;
  while (end < chars.length && isKeyChar(chars[end] ?? '')) {
    end += 1;
  }
  return end;
}

function isHeaderKey(key: string): boolean {
  return SENSITIVE_HEADER_KEYS.has(key.toLowerCase());
}

function isSensitiveKey(key: string): boolean {
  const lower = key.toLowerCase();
  if (isHeaderKey(lower)) {
    return true;
  }
  return SENSITIVE_KEY_FRAGMENTS.some((fragment) => lower.includes(fragment));
}

function isPathBoundary(chars: readonly string[], index: number): boolean {
  if (index === 0) {
    return true;
  }
  const previous = chars[index - 1] ?? '';
  return (
    /\s/.test(previous) ||
    ['=', ':', ',', ';', '(', '[', '{', '"', "'"].includes(previous)
  );
}

function startsAbsolutePath(chars: readonly string[], index: number): boolean {
  const current = chars[index];
  if (current === undefined) {
    return false;
  }
  if (current === '\\' && chars[index + 1] === '\\') {
    return true;
  }
  if (current === '/' && chars[index + 1] === '/') {
    return true;
  }
  if (
    /^[A-Za-z]$/.test(current) &&
    chars[index + 1] === ':' &&
    (chars[index + 2] === '\\' || chars[index + 2] === '/')
  ) {
    return true;
  }
  if (current === '/' && chars[index + 1] !== undefined) {
    const next = chars[index + 1] ?? '';
    if (next !== '/' && !/\s/.test(next)) {
      return true;
    }
  }
  return false;
}

function redactDelimitedPath(
  chars: readonly string[],
  index: number,
): { text: string; next: number; redactRest: boolean } | null {
  const opener = chars[index] ?? '';
  const closer = DELIMITED_PATH_CLOSERS[opener];
  if (!closer || !startsAbsolutePath(chars, index + 1)) {
    return null;
  }
  let cursor = index + 1;
  while (cursor < chars.length) {
    if (chars[cursor] === closer) {
      return {
        text: `${opener}[path]${closer}`,
        next: cursor + 1,
        redactRest: false,
      };
    }
    cursor += 1;
  }
  return { text: `${opener}[path]`, next: chars.length, redactRest: true };
}

function consumeValue(chars: readonly string[], start: number): number {
  if (start >= chars.length) {
    return start;
  }
  const first = chars[start] ?? '';
  if (first === '"' || first === "'") {
    let cursor = start + 1;
    while (cursor < chars.length) {
      if (chars[cursor] === first) {
        return cursor + 1;
      }
      cursor += 1;
    }
    return chars.length;
  }
  let cursor = start;
  while (cursor < chars.length) {
    const current = chars[cursor] ?? '';
    if (/\s/.test(current) || [',', ';', ')', ']', '}'].includes(current)) {
      break;
    }
    cursor += 1;
  }
  return cursor;
}

function nextWhitespace(chars: readonly string[], start: number): number {
  let index = start;
  while (index < chars.length && !/\s/.test(chars[index] ?? '')) {
    index += 1;
  }
  return index;
}

function containsSupportedTokenPrefix(token: string): boolean {
  return GITHUB_TOKEN_PREFIXES.some((prefix) => token.includes(prefix));
}

function sanitizeLine(line: string): string {
  const chars = Array.from(line.trim());
  const output: string[] = [];
  let index = 0;

  while (index < chars.length) {
    const ch = chars[index] ?? '';
    if (/\s/.test(ch)) {
      index += 1;
      while (index < chars.length && /\s/.test(chars[index] ?? '')) {
        index += 1;
      }
      if (output.length > 0 && index < chars.length) {
        output.push(' ');
      }
      continue;
    }

    const delimited = redactDelimitedPath(chars, index);
    if (delimited) {
      output.push(delimited.text);
      index = delimited.next;
      if (delimited.redactRest) {
        break;
      }
      continue;
    }

    if (startsAbsolutePath(chars, index) && isPathBoundary(chars, index)) {
      output.push('[path]');
      break;
    }

    const kEnd = keyEnd(chars, index);
    if (kEnd !== null) {
      const key = chars.slice(index, kEnd).join('');
      let separator = kEnd;
      while (separator < chars.length && chars[separator] === ' ') {
        separator += 1;
      }
      const separatorChar = chars[separator];
      if (
        (separatorChar === '=' || separatorChar === ':') &&
        isSensitiveKey(key)
      ) {
        output.push(key);
        if (isHeaderKey(key)) {
          output.push(': [REDACTED]');
          break;
        }
        output.push('=[REDACTED]');
        let valueStart = separator + 1;
        while (
          valueStart < chars.length &&
          /\s/.test(chars[valueStart] ?? '')
        ) {
          valueStart += 1;
        }
        index = consumeValue(chars, valueStart);
        continue;
      }
    }

    if (
      chars.slice(index, index + 6).join('').toLowerCase() === 'bearer' &&
      (index + 6 >= chars.length || !isKeyChar(chars[index + 6] ?? ''))
    ) {
      const wordEnd = index + 6;
      output.push(chars.slice(index, wordEnd).join(''));
      let valueStart = wordEnd;
      while (
        valueStart < chars.length &&
        /\s/.test(chars[valueStart] ?? '')
      ) {
        valueStart += 1;
      }
      if (valueStart < chars.length) {
        output.push(' [REDACTED]');
        index = consumeValue(chars, valueStart);
        continue;
      }
      index = wordEnd;
      continue;
    }

    const atTokenStart = index === 0 || /\s/.test(chars[index - 1] ?? '');
    if (atTokenStart) {
      const tokenEnd = nextWhitespace(chars, index);
      const token = chars.slice(index, tokenEnd).join('');
      if (containsSupportedTokenPrefix(token)) {
        output.push('[REDACTED]');
        index = tokenEnd;
        continue;
      }
    }

    output.push(ch);
    index += 1;
  }

  return output.join('').trim();
}

export function sanitizeFrontendDiagnosticMessage(raw: string): string {
  const lines: string[] = [];
  for (const line of raw.slice(0, MAX_RAW_LENGTH).split(/\r?\n/)) {
    const trimmed = line.trim();
    if (trimmed.length === 0) {
      continue;
    }
    const lower = trimmed.toLowerCase();
    if (
      trimmed.startsWith('at ') ||
      trimmed.startsWith('File "') ||
      lower.startsWith('stack trace') ||
      lower.startsWith('traceback')
    ) {
      continue;
    }
    lines.push(sanitizeLine(trimmed));
  }
  const joined = lines.join(' | ');
  if (joined.length <= MAX_SANITIZED_LENGTH) {
    return joined;
  }
  return `${joined.slice(0, MAX_SANITIZED_LENGTH - 1)}…`;
}

function sanitizeOperation(operation: string): string {
  const sanitized = operation
    .trim()
    .replace(/[^A-Za-z0-9._-]/g, '')
    .slice(0, MAX_OPERATION_LENGTH);
  return sanitized.length > 0 ? sanitized : 'frontend';
}

function sanitizeErrorCode(code: string | undefined): string | undefined {
  if (code && ALLOWED_ERROR_CODES.includes(code)) {
    return code;
  }
  return undefined;
}

async function sendDiagnosticRequest(
  request: ReportFrontendDiagnosticRequest,
): Promise<ReportFrontendDiagnosticResponse> {
  return invokeCommand(
    'report_frontend_diagnostic',
    { request },
    isReportFrontendDiagnosticResponse,
  );
}

export class FrontendDiagnosticReporter {
  private windowStarted = 0;
  private count = 0;

  constructor(
    private readonly send: (
      request: ReportFrontendDiagnosticRequest,
    ) => Promise<ReportFrontendDiagnosticResponse> = sendDiagnosticRequest,
    private readonly now: () => number = () => Date.now(),
  ) {}

  async report(input: FrontendDiagnosticInput): Promise<void> {
    const current = this.now();
    if (current - this.windowStarted >= RATE_LIMIT_WINDOW_MS) {
      this.windowStarted = current;
      this.count = 0;
    }
    if (this.count >= RATE_LIMIT_EVENTS) {
      return;
    }
    this.count += 1;

    const message = sanitizeFrontendDiagnosticMessage(input.message);
    if (message.trim().length === 0) {
      return;
    }
    const errorCode = sanitizeErrorCode(input.errorCode);
    const request: ReportFrontendDiagnosticRequest = {
      level: input.level,
      component: input.component,
      operation: sanitizeOperation(input.operation),
      message,
      ...(errorCode === undefined ? {} : { errorCode }),
    };
    try {
      await this.send(request);
    } catch {
      // Diagnostics are best-effort. Never report diagnostics failures
      // recursively, otherwise a broken IPC channel can create an error loop.
    }
  }
}

const defaultReporter = new FrontendDiagnosticReporter();

export async function reportDiagnostic(
  input: FrontendDiagnosticInput,
): Promise<void> {
  await defaultReporter.report(input);
}
