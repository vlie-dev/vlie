//! tests: J20005 value-return-in-value-lambda
//! expect: none
//! verdict: javac 25.0.5 accept h=27fa4eac3ee60784
class T { void f() { java.util.function.Supplier<Integer> s = () -> { return 1; }; } }
