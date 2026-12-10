import * as $private from "./private.js";

// a string name, so auto-import never offers it
export { $private as "private: not bound by semver, breaks every release. on purpose." };
