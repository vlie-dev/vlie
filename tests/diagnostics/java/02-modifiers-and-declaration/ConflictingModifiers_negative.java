//! expect: none
//! verdict: javac 25.0.5 accept h=379f7db8b1b126fc
abstract class Foo {
    public static void several() {}
    public void single() {}
    protected abstract void hook();
    abstract static class Nested {}
    private abstract class Inner { abstract void f(); }
    interface Holder { abstract static interface Member {} }
}
