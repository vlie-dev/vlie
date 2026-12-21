class QualifiedGenericTypes {
    class Outer<S> {
        class Inner<T> {}
    }

    void casts(Object p) {
        Object o1 = (Outer<Integer>.Inner<Long>) p;
        Object o2 = (Outer<? extends Number>.Inner<Long>) p;
    }

    void locals() {
        Outer<?>.Inner<String> f1 = null;
        Outer<Integer>.Inner<Long> f2 = null;
    }
}
