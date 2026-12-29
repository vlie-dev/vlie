//! verdict: javac 27.0.1.1 reject h=7e76c4b17d0c8687 compiler.err.try.without.catch.finally.or.resource.decls@6:9 compiler.err.illegal.start.of.expr@6:27
// javac reports a `try` with no catch, finally or resource after its body,
// as an ordinary error, so the syntax error in the body hides nothing.
class Tries {
    void m() {
        try { int x = 1 + ; }
//      ^^^ J01068 syntax-error-in-body
//                        ^ J01008
    }
}
