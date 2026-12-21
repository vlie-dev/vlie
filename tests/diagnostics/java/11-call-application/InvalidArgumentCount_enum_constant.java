//! tests: J11001 enum-constant-arguments
//! verdict: javac 25.0.5 reject h=d1ed10fee7397015 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@4:5 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@6:9
enum Level {
    LOW,
//  ^ J11001 enum-constant-arguments
    HIGH(1, 2),
//      ^ J11001 enum-constant-arguments
    TOP(3) {
    };

    Level(int rank) {
    }
}
