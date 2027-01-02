//! verdict: javac 27.0.1.1 reject h=5e06ddfc78384074 compiler.err.illegal.default.super.call(compiler.misc.overridden.default,-)@9:32
interface Root<T> { default void read(T value) {} }
interface Left extends Root<String> {}
interface Right extends Root<String> { default void read(String value) {} }
class Host {
    void outer() {
        class Local implements Left, Right {
            void run() {
                Left.super.read("value"); //~ J07019 method-overridden-with-parameters
            }
        }
    }
}
