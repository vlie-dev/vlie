//! verdict: javac 27.0.1.1 reject h=e037843f61ae08e1 compiler.err.not.exhaustive.details@3:31
sealed interface S permits A, M {} final class A implements S {} sealed interface M extends S permits B, C {} final class B implements M {} final class C implements M {}
class T { int f(S s) { return switch (s) { case A a -> 1; case B b -> 2; }; } }
//                            ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22001 nested-sealed-subtype-missing
