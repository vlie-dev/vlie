//! tests: J13010 intersection-components
//! tests: J13026 intersection-components
//! tests: J13027 intersection-components
//! tests: J13010 generic-intersection-components
//! tests: J13026 generic-intersection-components
//! tests: J13027 generic-intersection-components
//! verdict: javac 27.0.1.1 reject h=a799aae2872c4e20 compiler.err.types.incompatible(compiler.misc.incompatible.diff.ret,-)@19:19 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@21:6 compiler.err.types.incompatible(compiler.misc.incompatible.abstract.default,-)@23:6 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@31:6 compiler.err.types.incompatible(compiler.misc.incompatible.abstract.default,-)@33:6 compiler.err.types.incompatible(compiler.misc.incompatible.diff.ret,-)@36:6 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@41:20 compiler.err.types.incompatible(compiler.misc.incompatible.abstract.default,-)@43:20 compiler.err.types.incompatible(compiler.misc.incompatible.diff.ret,-)@46:20 compiler.err.types.incompatible(compiler.misc.incompatible.diff.ret,-)@52:20 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@54:20 compiler.err.types.incompatible(compiler.misc.incompatible.abstract.default,-)@56:20 compiler.err.types.incompatible(compiler.misc.incompatible.diff.ret,-)@58:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@62:21 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@62:31
// An intersection type inherits from its components as an abstract class
// does, in a cast and in the bounds of a type parameter.
class Intersections {
    interface Narrow { int get(); }
    interface Wide { long get(); }
    interface Holder<T> { T get(); }
    interface First { default void run() {} }
    interface Second { default void run() {} }
    interface Third { void run(); }
    interface Narrower extends Narrow { int get(); }

    class OfClass<T extends Narrow & Wide> {}
//                ^ J13027 intersection-components
    <T extends First & Second> void ofMethod() {}
//   ^ J13010 intersection-components
    <T extends First & Third> void mixed() {}
//   ^ J13026 intersection-components
    <T extends Narrower & Narrow> void overridden() {}

    interface Generic<T> { default void run() {} T get(); void put(T t); }
    interface Text { default void put(String s) {} }
    interface Whole { Integer get(); }

    <T extends Generic<String> & First> void genericBesideDefault() {}
//   ^ J13010
    <T extends Generic<String> & Text> void genericParameter() {}
//   ^ J13026
    <T extends Generic<Integer> & Text> void otherParameter() {}
    <T extends Generic<String> & Whole> void genericReturn() {}
//   ^ J13027
    <T extends Generic<Integer> & Whole> void sameReturn() {}

    void genericCasts(Object o) {
        Object a = (Generic<String> & First) o;
//                  ^ J13010
        Object b = (Generic<String> & Text) o;
//                  ^ J13026
        Object c = (Generic<Integer> & Text) o;
        Object d = (Generic<String> & Whole) o;
//                  ^ J13027
        Object e = (Generic<Integer> & Whole) o;
    }

    void casts(Object o) {
        Object a = (Narrow & Wide) o;
//                  ^ J13027
        Object b = (First & Second) o;
//                  ^ J13010
        Object c = (First & Third) o;
//                  ^ J13026
        Object d = (Holder<String> & Narrow) o;
//                  ^ J13027
        Object e = (Narrower & Narrow) o;
        Object f = (Holder<String> & First) o;
        Object g = (Missing & Absent) o;
//                  ^ J06007
//                            ^ J06007
    }

    interface SharedDefault<T> { default void shared() {} }
    interface SubSharedDefault extends SharedDefault<String> {}
    <T extends SharedDefault<String> & SubSharedDefault> void sharedDefaultViaSub() {}
}
