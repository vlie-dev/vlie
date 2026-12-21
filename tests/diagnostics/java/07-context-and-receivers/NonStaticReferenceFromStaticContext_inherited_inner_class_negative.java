//! tests: J07001 inherited-inner-class
//! expect: none
//! verdict: javac 25.0.5 accept h=1e214dd0460b09da
abstract class Writer<S> {
    protected abstract Unresolved create();

    protected class Unresolved {
        S value;
    }

    static class ForCreation<U> extends Writer<U> {
        @Override
        protected Unresolved create() {
            return new Unresolved();
        }
    }
}
