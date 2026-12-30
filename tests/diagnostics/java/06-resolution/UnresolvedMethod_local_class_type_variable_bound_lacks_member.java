//! tests: J06005 local-class-type-variable-bound-lacks-member
//! verdict: javac 27.0.1.1 reject h=cb9b90721bb19f53 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@11:32
// A local class's type variable has only its declared bounds' members, so
// a method none of them declares isn't found (JLS 4.9, 15.12.1).
class LocalBoundMissing {
    void m() {
        class Attempt<N extends Number & Comparable<? super N>> {
            N constant;

            int size() {
                return constant.size();
//                     ^ J06005 local-class-type-variable-bound-lacks-member
            }
        }
    }
}
