import type * as $ from "./taba.js";
declare namespace serde_json.value {
  export type Value =
    | null
    | boolean
    | number
    | string
    | $.serde_json.value.Value[]
    | {
        [key: string]: $.serde_json.value.Value;
      };
  export namespace Value {
    export type Input =
      | null
      | boolean
      | number
      | string
      | $.serde_json.value.Value.Input[]
      | {
          [key: string]: $.serde_json.value.Value.Input;
        };
  }
}
declare namespace taba.rpc.sessions {
  /** A session's id. */
  export type SessionId = number;
  export namespace SessionId {
    /** A session's id. */
    export type Input = number;
  }
}
declare namespace taba.rpc.wire {
  /** What a frame answers its message with. */
  export type Answer =
    | {
        kind: "Value";
        value: $.serde_json.value.Value;
      }
    | {
        kind: "Error";
        value: $.serde_json.value.Value;
      }
    | {
        kind: "Reject";
        value: $.taba.rpc.wire.Rejection;
      };
  export namespace Batch {
    /** A session's [`Message`]s, in the order TypeScript sent them. */
    export type Input = [$.taba.rpc.sessions.SessionId.Input, $.taba.rpc.wire.Message.Input[]];
  }
  /** What a poll returns. */
  export type Frame =
    | {
        kind: "Call";
        value: [number, $.taba.rpc.wire.Answer];
      }
    | {
        kind: "Next";
        value: [number, $.taba.rpc.wire.Answer | null];
      };
  export namespace Message {
    /**
     * Requests from TypeScript.
     *
     * `value` comes last for [`RawValue`]'s deferred parsing.
     */
    export type Input =
      | {
          kind: "Call";
          value: [number, string, $.serde_json.value.Value.Input];
        }
      | {
          kind: "AsyncIter";
          value: [number, string, $.serde_json.value.Value.Input];
        }
      | {
          kind: "Next";
          value: number;
        }
      | {
          kind: "Cancel";
          value: number;
        };
  }
  /** Why [`taba`](crate) rejected a request. */
  export type Rejection =
    | {
        kind: "Unknown";
        value: string;
      }
    | {
        kind: "Invalid";
        value: string;
      }
    | {
        kind: "Unencodable";
        value: string;
      }
    | {
        kind: "Panic";
        value: string;
      };
}
export type { serde_json, taba };
