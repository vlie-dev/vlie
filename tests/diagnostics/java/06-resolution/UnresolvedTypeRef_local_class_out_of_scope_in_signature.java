//! tests: J06007 local-class-out-of-scope-in-signature
//! verdict: javac 27.0.1.1 reject h=6003690d518be76e compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@12:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@21:13
// A local class is in scope from its declaration to the end of its block
// (JLS 6.3), so a sibling's signature names neither a class of a block
// that has ended nor one declared after it.
class Holders {
    void ended() {
        {
            class Handler {}
        }
        class Builder {
            Handler build() {
//          ^^^^^^^ J06007 local-class-out-of-scope-in-signature
                return null;
            }
        }
    }

    void later() {
        class Builder {
            Handler build() {
//          ^^^^^^^ J06007 local-class-out-of-scope-in-signature
                return null;
            }
        }
        class Handler {}
    }

    void inScope() {
        class Handler {}
        {
            class Builder {
                Handler build() {
                    return new Handler();
                }
            }
        }
    }
}
