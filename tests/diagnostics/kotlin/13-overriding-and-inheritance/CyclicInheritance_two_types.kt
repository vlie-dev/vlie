//! tests: K13001 two-types
interface A : B
       // ^ K13001

interface B : A
       // ^ K13001
