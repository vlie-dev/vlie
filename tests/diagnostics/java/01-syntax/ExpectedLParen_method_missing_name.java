//! verdict: javac 25.0.5 reject h=52bbdd343340de3b compiler.err.expected@4:9 compiler.err.expected@4:10
class A {
    void m() {}
    void = 3;
//      ^ J01019
//       ^ J01022 method-name-without-parameter-list
}
