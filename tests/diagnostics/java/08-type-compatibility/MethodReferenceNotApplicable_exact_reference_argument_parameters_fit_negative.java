//! tests: J08010 exact-reference-argument-parameters-fit
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ca8b4319bd8ec013
// An exact method reference whose method takes the function type's
// parameters, by subtyping, boxing or as an unbound receiver, applies, and
// one whose parameter is a candidate's type variable waits for inference. A
// class file's parameter types are compared without the nullness its
// signature reading gives them.
class FittingReferences {
    interface S {
        int apply(String s);
    }

    interface I {
        int apply(int i);
    }

    interface R {
        int apply(MRef r, String s);
    }

    interface G<T> {
        int apply(T t);
    }

    static class MRef {
        static int len(CharSequence s) {
            return 0;
        }

        static int boxed(Integer i) {
            return i;
        }

        int self(String s) {
            return 0;
        }
    }

    static void fine(S s) {}

    static void prim(I i) {}

    static void unbound(R r) {}

    static <T> void generic(G<T> g) {}

    void run(MRef r) {
        fine(MRef::len);
        fine(r::self);
        prim(MRef::boxed);
        unbound(MRef::self);
        generic(MRef::len);
    }

    void library(java.util.Optional<String[]> protocols, javax.net.ssl.SSLParameters params) {
        protocols.ifPresent(params::setProtocols);
    }
}
