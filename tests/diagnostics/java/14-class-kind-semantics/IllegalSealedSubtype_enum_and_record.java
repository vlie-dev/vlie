//! tests: J14016 unlisted-implementation
//! varies: named enum and record subtypes, including a local enum, and the first unpermitted superinterface
//! verdict: javac 27.0.1.1 reject h=c8f93276107f3e2b compiler.err.cant.inherit.from.sealed@8:9 compiler.err.cant.inherit.from.sealed@11:1 compiler.err.cant.inherit.from.sealed@12:1
sealed interface S permits Host {}
sealed interface T permits Host {}
final class Host implements S, T {
    void body() {
        enum Local implements T, S { ; } //~ J14016
    }
}
record R() implements S, T {} //~ J14016
enum E implements S, T { ; } //~ J14016
