//! tests: J08001 bare-enum-constant
//! verdict: javac 27.0.1.1 reject h=d6f7ec8bbc295f19 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:29 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@28:30
enum Color {
    RED {
        @Override
        Color next() {
            int fromBody = GREEN;
//                         ^ J08001 bare-enum-constant
            return GREEN;
        }
    },
    GREEN {
        @Override
        Color next() {
            return RED;
        }
    };

    abstract Color next();

    int rank() {
        String fromMethod = RED;
//                          ^ J08001 bare-enum-constant
        return 0;
    }

    static class Nested {
        Integer fromNested = GREEN;
//                           ^ J08001 bare-enum-constant
    }
}
