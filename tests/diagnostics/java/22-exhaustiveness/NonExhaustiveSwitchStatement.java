//! verdict: javac 27.0.1.1 reject h=7cf8d6bc9b07f483 compiler.err.not.exhaustive.statement.details@3:25
sealed interface S permits A, B {} final class A implements S {} final class B implements S {}
class T { void f(S s) { switch (s) { case A a -> {} } } }
                     // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22002 sealed-subtype-missing
