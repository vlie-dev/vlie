//! verdict: javac 27.0.1.1 reject h=ce340ef1776ca8c2 compiler.err.not.exhaustive.statement.details@3:25
sealed interface S permits A, B {} final class A implements S {} final class B implements S {}
class T { void f(S s) { switch (s) { case A a: break; } } }
//                      ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22002 colon-form-subtype-missing
