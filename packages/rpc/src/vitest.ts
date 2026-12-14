import { TestRunner, onTestFinished } from "vitest";
import { mockingWith, type Procedures, type Runner } from "./test.js";

export { err, ok, panic } from "./test.js";

export interface Mock<P extends Procedures> {
  /**
   * Answers the procedure `binding` calls with `handler`, in Rust's place, until the test ends.
   *
   * Each test has its own mocks, so call `mock` in a test or a `beforeEach`. Concurrent tests need
   * Vitest 5.2 on Node.
   */
  <T extends P[keyof P]>(binding: T, handler: NoInfer<T>): void;
}

const vitest: Runner = {
  test() {
    const test = TestRunner.getCurrentTest();
    if (!test) throw new Error("no test is running");
    return test;
  },
  finally: onTestFinished,
};

/** Answers every procedure in Rust's place, through the `mock` it returns. */
export function mocking<P extends Procedures>(procedures: P): Mock<P> {
  return mockingWith(vitest, procedures);
}
