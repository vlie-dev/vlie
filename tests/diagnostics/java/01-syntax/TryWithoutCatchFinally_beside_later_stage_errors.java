//! verdict: javac 25.0.5 reject h=eae61f20b46dd9ea compiler.err.try.without.catch.finally.or.resource.decls@4:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:17
class Tries {
    void m() {
        try {}
//      ^^^ J01068 beside-later-stage-errors
        int x = "s";
//~^ J08001
    }
}
