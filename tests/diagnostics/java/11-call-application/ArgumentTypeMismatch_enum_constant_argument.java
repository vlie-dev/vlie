//! tests: J11003 enum-constant-argument
//! verdict: javac 27.0.1.1 reject h=2f0b990826204f13 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@4:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:9
enum Level {
    LOW("low"),
//      ^ J11003 enum-constant-argument
    HIGH(2),
    TOP(
        "top");
//      ^ J11003 enum-constant-argument

    Level(int rank) {
    }
}
