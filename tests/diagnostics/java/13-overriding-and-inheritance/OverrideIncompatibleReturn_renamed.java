//! verdict: javac 27.0.1.1 reject h=0a54cb2b1b76ef35 compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@7:16
class Base {
    <T> T id(T t) { return t; }
    <T extends Comparable<T>> T copy(T t) { return t; }
}
class Child extends Base {
    <S> Object id(S s) { return s; } //~ J13004 rigid-method-variable
    <S extends Comparable<S>> S copy(S s) { return s; }
}
