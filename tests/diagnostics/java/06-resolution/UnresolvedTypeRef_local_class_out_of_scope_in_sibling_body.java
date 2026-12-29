//! tests: J06007 local-class-out-of-scope-in-sibling-body
//! verdict: javac 27.0.1.1 reject h=d258811be7b1a181 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@10:28
// A local class is in scope from its declaration to the end of its block
// (JLS 6.3), so a sibling's method body, read where the sibling is
// declared, names no class declared after it.
class Holders {
    void later() {
        class Builder {
            Object build() {
                return new Handler();
//~^ J06007 local-class-out-of-scope-in-sibling-body
            }
        }
        class Handler {}
    }

    void inScope() {
        class Handler {}
        class Builder {
            Object build() {
                return new Handler();
            }
        }
    }
}
