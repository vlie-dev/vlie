//! verdict: javac 27.0.1.1 reject h=3d605a580ba6d7b9 compiler.err.illegal.default.super.call(compiler.misc.overridden.default,-)@15:28
interface Parent<T> {
    default void choose(T value) { }
    default void choose(boolean value) { }
}

interface Branch extends Parent<String> { }

interface Better extends Parent<String> {
    default void choose(String value) { }
}

class Example implements Branch, Better {
    void run() {
        Branch.super.choose("text");
//~^ J07019 method-overridden-with-parameters
    }
}
