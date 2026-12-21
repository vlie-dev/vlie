//! tests: J13010 inherited-member-type-parameter
//! verdict: javac 25.0.5 reject h=4717fe16f86aec1b compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@15:1
interface Base {
    interface Key {}
}

interface Keyed extends Base {
    default void use(Key key) {}
}

interface Qualified {
    default void use(Base.Key key) {}
}

class Both implements Keyed, Qualified {}
//~^ J13010 inherited-member-type-parameter
