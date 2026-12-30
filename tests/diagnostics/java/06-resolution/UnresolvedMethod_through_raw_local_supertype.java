//! tests: J06005 method-missing-through-raw-local-supertype
//! verdict: javac 27.0.1.1 reject h=59191ad35a74c25c compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@24:28
// A local class whose `extends` clause names a generic local class raw has
// the erasures of that class's supertypes as its own (JLS 4.8), so `C`
// reaches `A` raw, not as `A<T>` with `B`'s `T` left in place. Passing a `C`
// to `first(A<X>)` takes an unchecked conversion, and the call's type is the
// erasure of `X`, `Object` (JLS 15.12.2.6), which has no `intValue`. A `D`
// that gives `B` its argument reaches `A<Integer>` and keeps `Integer`.
class LocalRawSupertype {
    void m() {
        abstract class A<U> {
            abstract U get();
        }
        abstract class B<T extends Number> extends A<T> {}
        abstract class C extends B {}
        abstract class D extends B<Integer> {}
        class Util {
            <X> X first(A<X> a) {
                return a.get();
            }
        }
        C c = null;
        D d = null;
        new Util().first(c).intValue(); //~ J06005 method-missing-through-raw-local-supertype
        int n = new Util().first(d).intValue();
    }
}
