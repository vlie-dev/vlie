//! verdict: javac 27.0.1.1 reject h=a7959be69069b884 compiler.err.anonymous.diamond.method.does.not.override.superclass(compiler.misc.diamond.anonymous.methods.implicitly.override,-)@5:14
class Task<T> { void run(int n) {} }
class Use {
    Task<String> task = new Task<>() {
        void run(String name) {} //~ J13020 same-name-different-parameters
        void run(int n) {}
    };
}
