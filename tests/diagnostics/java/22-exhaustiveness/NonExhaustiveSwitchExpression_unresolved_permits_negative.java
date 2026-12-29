//! tests: J22001 unresolved-permitted-subtype
//! tests: J22002 unresolved-permitted-subtype
//! verdict: javac 27.0.1.1 reject h=5c78425ec3c53825 compiler.err.cant.resolve(-,kindname.class)@4:34 compiler.err.cant.resolve(-,kindname.class)@8:52 compiler.err.not.exhaustive.details@12:29 compiler.err.not.exhaustive.statement.details@13:23
sealed interface S permits A, B, Missing {} //~ J06007
final class A implements S {}
final class B implements S {}
sealed interface Root permits Branch, Other {}
sealed interface Branch extends Root permits Leaf, MissingNested {} //~ J06007
final class Leaf implements Branch {}
final class Other implements Root {}
class T {
    int f(S value) { return switch (value) { case A a -> 1; }; }
    void g(S value) { switch (value) { case A a -> {} } }
    int nested(Root value) { return switch (value) { case Leaf l -> 1; }; }
    void nestedStatement(Root value) { switch (value) { case Leaf l -> {} } }
}
