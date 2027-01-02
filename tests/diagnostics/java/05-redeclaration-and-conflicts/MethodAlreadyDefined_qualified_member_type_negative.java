//! tests: J05007 overloads-differ-in-parameter-types
//! varies: a qualified member segment named like its method type parameter
//! verdict: javac 27.0.1.1 accept h=a6a5740479f0019c
//! expect: none
// Renaming a method's own type variables must preserve the member names
// of qualified class types (JLS 6.5.5, 8.4.2).
class Outer {
    static class T {}
    static class U {}
}
class Distinct {
    <T> void f(Outer.T a) {}
    <U> void f(Outer.U b) {}
}
