//! tests: J06001 leading-segment-is-a-type
//! expect: none
//! verdict: javac 25.0.5 accept h=a8366fa26fea7a22
class Outer { static int field = 1; } class C { int a() { int local = 2; return local; } int b() { return Outer.field; } }
