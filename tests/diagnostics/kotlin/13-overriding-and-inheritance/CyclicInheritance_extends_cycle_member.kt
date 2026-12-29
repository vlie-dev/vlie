//! tests: K13001 extends-cycle-member
// `C` inherits from a cycle without being part of it.
interface A : B //~ K13001
interface B : A //~ K13001
interface C : A
