//! tests: J22001 sealed-subinterface-pattern
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b9b829beba08dc15
sealed interface S permits A, M {} final class A implements S {} sealed interface M extends S permits B, C {} final class B implements M {} final class C implements M {}
class T { int f(S s) { return switch (s) { case A a -> 1; case M m -> 2; }; } }
