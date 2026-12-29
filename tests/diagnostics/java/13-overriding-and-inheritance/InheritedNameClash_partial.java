//! verdict: javac 27.0.1.1 reject h=8605379fa02f817d compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:14 compiler.err.name.clash.same.erasure.no.override@8:10 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:25
class Pair<A, B> {}
class Base {
    void put(Pair<String, Integer> pair) {}
    void put(Missing a) {} //~ J06007
}
class Child extends Base {
    void put(Pair<Long, Unknown> pair) {} //~ J06007
    //~^ J13023 resolved-argument-mismatch
}
