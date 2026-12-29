//! tests: K13001 unresolved-supertype
interface A : B
interface B : Missing //~ K06001
