//! verdict: javac 27.0.1.1 reject h=6426ce64fe3e10d3 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@3:20 compiler.err.expected@3:30
class Arrays {
    int[][] grid = new int[][2];
//~^ J01091 size-after-empty-brackets
//                 ^ J08001
}
