/** `package.json > taba` */
export interface Config {
  /**
   * Path to the app's `Cargo.toml`.
   *
   * Without it, cargo looks in `package.json`'s directory and then each parent.
   */
  manifest?: string;

  /** Path to the directory the TypeScript goes in. */
  bindings: string;

  /** Deletes everything else in `bindings`. */
  prune?: boolean;

  format?: Format;
}

export interface Format {
  /** Run on each file's code, with its path as the last argument. */
  stdin?: Command;

  /** Run once every file is written. */
  after?: Command;
}

export type Command = [program: string, ...args: string[]];
