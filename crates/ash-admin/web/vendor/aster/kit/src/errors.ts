// What went wrong with a call, in the codes of the Connect and gRPC
// protocols (which the region gateway speaks): the kit's own client
// (api/) throws ApiError, and an error of connect-es (ConnectError) is read
// the same way, so pages need not know which client made the call.

/** The codes, in their wire form. */
export const ERROR_CODES = [
  'canceled',
  'unknown',
  'invalid_argument',
  'deadline_exceeded',
  'not_found',
  'already_exists',
  'permission_denied',
  'resource_exhausted',
  'failed_precondition',
  'aborted',
  'out_of_range',
  'unimplemented',
  'internal',
  'unavailable',
  'data_loss',
  'unauthenticated',
] as const;
export type ErrorCode = (typeof ERROR_CODES)[number];

/** An error of the API: its code, what the server said, and the HTTP status when there was one. */
export class ApiError extends Error {
  readonly code: ErrorCode;
  /** What the server said, without the code before it. */
  readonly rawMessage: string;
  readonly status?: number;
  readonly details?: readonly unknown[];
  /**
   * The service's own, finer code, when it gave one (the `Relay-Error`
   * header of a service on the SDK): VERSION_CONFLICT, NOT_AUTHORITY,
   * SHARD_FROZEN, ... Branch on it rather than on the message.
   */
  readonly relayCode?: string;
  /** With a version conflict: the version the record is at now (a 64-bit integer, as text). */
  readonly currentVersion?: string;

  constructor(
    code: ErrorCode,
    message: string,
    options: {
      status?: number;
      details?: readonly unknown[];
      cause?: unknown;
      relayCode?: string;
      currentVersion?: string;
    } = {},
  ) {
    super(message ? `[${code}] ${message}` : `[${code}]`, { cause: options.cause });
    this.name = 'ApiError';
    this.code = code;
    this.rawMessage = message;
    this.status = options.status;
    this.details = options.details;
    this.relayCode = options.relayCode;
    this.currentVersion = options.currentVersion;
  }
}

export function isErrorCode(x: unknown): x is ErrorCode {
  return typeof x === 'string' && (ERROR_CODES as readonly string[]).includes(x);
}

/** An error of connect-es, known by its shape: a numbered code (1 = canceled … 16 = unauthenticated) and rawMessage. */
function connectCode(err: unknown): ErrorCode | undefined {
  if (!(err instanceof Error) || err instanceof ApiError) return undefined;
  const { code, rawMessage } = err as { code?: unknown; rawMessage?: unknown };
  if (typeof code !== 'number' || typeof rawMessage !== 'string') return undefined;
  return ERROR_CODES[code - 1];
}

/** errorCode is the API's error code in its wire form: "permission_denied", "not_found"; "unknown" for anything else. */
export function errorCode(err: unknown): ErrorCode {
  if (err instanceof ApiError) return err.code;
  return connectCode(err) ?? 'unknown';
}

/** errorText is what the server said, without the code before it. */
export function errorText(err: unknown): string {
  if (err instanceof ApiError) return err.rawMessage || err.code;
  const code = connectCode(err);
  if (code) return (err as unknown as { rawMessage: string }).rawMessage || code;
  if (err instanceof Error) return err.message;
  return String(err);
}

export function isCode(err: unknown, code: ErrorCode): boolean {
  return (err instanceof ApiError || connectCode(err) !== undefined) && errorCode(err) === code;
}

export function isUnauthenticated(err: unknown): boolean {
  return isCode(err, 'unauthenticated');
}

/** The service's codes after which the same call may be sent again unchanged (the SDK's relayerr.Retryable). */
const RETRYABLE_RELAY = new Set(['SHARD_FROZEN', 'AUTHORITY_UNAVAILABLE', 'NOT_AUTHORITY']);

/**
 * Whether the same call may be sent again unchanged, with the same
 * operation id (`CallOptions.operation`): the service said so by its own
 * code, or, when it gave none, the call did not get an answer
 * (`unavailable`, `deadline_exceeded`). A write repeated with its operation
 * id is applied once.
 */
export function isRetryable(err: unknown): boolean {
  if (err instanceof ApiError && err.relayCode) return RETRYABLE_RELAY.has(err.relayCode);
  const code = errorCode(err);
  return (
    (err instanceof ApiError || connectCode(err) !== undefined) &&
    (code === 'unavailable' || code === 'deadline_exceeded')
  );
}
