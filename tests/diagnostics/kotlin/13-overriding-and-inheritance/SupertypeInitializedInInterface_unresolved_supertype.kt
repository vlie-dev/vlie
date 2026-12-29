//! tests: K13002 unresolved-supertype
interface Bad : Missing()
//~^ K13002
//~^^ K06001
