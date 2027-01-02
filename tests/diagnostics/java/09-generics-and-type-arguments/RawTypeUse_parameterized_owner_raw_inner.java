//! tests: J09010 generic-type-named-without-arguments
//! tests: J09008 generic-inner-named-raw
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 reject h=d33e92d7a0101d66 compiler.err.improperly.formed.type.param.missing@10:13 compiler.warn.raw.class.use@10:13 compiler.warn.raw.class.use@14:10
class Outer<T> {
    class Inner<U> {}
    static class Static<V> {}
}
class C {
    Outer<C>.Inner raw;
    //~^ J09008 generic-inner-named-raw
    //~^^ J09010 generic-type-named-without-arguments
    Outer<C>.Inner<C> typed;
    Outer.Static memberRaw;
    //~^ J09010 generic-type-named-without-arguments
    Outer.Static<C> memberTyped;
}
