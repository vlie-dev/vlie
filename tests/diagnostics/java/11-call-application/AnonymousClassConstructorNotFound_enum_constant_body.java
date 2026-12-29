//! tests: J11015 enum-constant-body
//! verdict: javac 27.0.1.1 reject h=5c1bb446b91e610a compiler.err.cant.resolve.args(-,kindname.constructor)@6:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:10
enum Level {
    LOW(1) {
    },
    HIGH("high") {
//      ^ J11015 enum-constant-body
//       ^ J11003
        int rank() {
            return 2;
        }
    };

    Level(int rank) {
    }
}
