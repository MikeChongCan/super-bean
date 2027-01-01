import type {
  Directive,
  UnresolvedPosting,
  Draft,
  Diagnostic,
  BalanceRow,
  Price,
  Options,
  Table,
  Operation,
  Edit,
} from './records.js';
export * from './records.js';
export interface Child {
  name: string;
  directory: boolean;
}
export interface FileData {
  bytes: Uint8Array;
  modifiedNs?: string;
}
export type Contents = FileData | Uint8Array | string;
export interface FileSource {
  read(path: string): Promise<Contents>;
  list(path: string): Promise<Child[]>;
  exists(path: string): Promise<boolean>;
}
export interface PythonPlugins {
  files: Record<string, string>;
  signal?: AbortSignal;
  seed?: number;
  packages?: 'xxhash'[];
  timeoutMs?: number;
  startupMs?: number;
  onReady?: (elapsedMs: number) => void;
  onStart?: (module: string) => void;
}
export interface LoadOptions {
  entry: string;
  files: FileSource;
  plugins?: PythonPlugins;
  signal?: AbortSignal;
}
export interface Snapshot {
  readonly count: number;
  editable(index: number): Promise<Draft>;
  edit(index: number, operation: Operation): Promise<Edit>;
  directives(start?: number, count?: number): Promise<Directive[]>;
  unresolved(start?: number, count?: number): Promise<UnresolvedPosting[]>;
  errors(start?: number, count?: number): Promise<Diagnostic[]>;
  prices(start?: number, count?: number): Promise<Price[]>;
  balances(
    start?: number,
    count?: number,
    date?: string,
    children?: boolean,
  ): Promise<BalanceRow[]>;
  options(): Promise<Options>;
  query(sql: string, today?: string, numberify?: boolean): Promise<Table>;
  close(): void;
}
export interface FormatOptions {
  prefix_width?: number;
  num_width?: number;
  currency_column?: number;
}
export function memorySource(files: Record<string, Contents>): FileSource;
export function directorySource(directory: FileSystemDirectoryHandle): FileSource;
export function loadLedger(options: LoadOptions): Promise<Snapshot>;
export function format(text: string, options?: FormatOptions): Promise<string>;
export function edit(text: string, index: number, operation: Operation): Promise<Edit>;
export function applyEdit(text: string, change: Edit): Promise<string>;
