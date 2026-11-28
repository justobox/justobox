/** Alpine APIs used by the first-party components with the vendored CSP bundle. */
declare const Alpine: {
  data<T>(name: string, factory: () => T): void;
  nextTick(callback: () => void): Promise<void>;
};
