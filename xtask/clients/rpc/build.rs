use taba::{
    // WARNING: `__private` isn't public API, don't use it outside this repo
    __private::rpc::{Header, Message},
    rpc::Answer,
};
use taba_build::TypeScript;

fn main() {
    TypeScript::new().output::<Answer>().input::<Message<Header>>().write().unwrap();
}
