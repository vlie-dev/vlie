//! verdict: javac 27.0.1.1 reject h=427765462546c19b compiler.err.sealed.or.non.sealed.local.classes.not.allowed@5:9 compiler.err.sealed.or.non.sealed.local.classes.not.allowed@6:9 compiler.err.sealed.or.non.sealed.local.classes.not.allowed@7:9 compiler.err.sealed.or.non.sealed.local.classes.not.allowed@8:9
// No kind of local class or interface is `sealed` or `non-sealed`.
class Locals {
    void run() {
        sealed enum A { ONE } //~ J14029 other-local-kinds
        non-sealed enum B { ONE } //~ J14029 other-local-kinds
        sealed interface C {} //~ J14029 other-local-kinds
        non-sealed interface D {} //~ J14029 other-local-kinds
    }
}
