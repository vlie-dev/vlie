//! tests: J11003 enum-constant-argument-raw-diagnostics
//! options: -XDrawDiagnostics
//! verdict: javac 27.0.1.1 reject h=9a4490dd23bf4a72 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.constructor)@5:8 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.constructor)@7:9
enum Level {
    LOW("low"),
//     ^ J11003 enum-constant-argument-raw-diagnostics
    HIGH("high") {
//      ^ J11003 enum-constant-argument-raw-diagnostics
    };

    Level(int rank) {
    }
}
