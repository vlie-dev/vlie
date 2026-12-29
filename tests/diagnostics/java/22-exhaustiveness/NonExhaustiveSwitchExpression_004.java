//! verdict: javac 27.0.1.1 reject h=36d6e078fef0cc80 compiler.err.not.exhaustive.details@3:31
sealed interface S permits A, B {} final class A implements S {} final class B implements S {}
class T { int f(S s) { return switch (s) { case A a -> 1; }; } }
                           // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22001 sealed-subtype-missing
