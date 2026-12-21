//! tests: J11006 rigid-enclosing-type-param-functional-overload
//! expect: none
//! verdict: javac 25.0.5 accept h=b40b3ca92f31aa97
interface Scalar<T> {
    T value();
}
class Repeated<T> {
    Repeated(int n, T item) {
        this(n, () -> item);
    }
    Repeated(int n, Scalar<? extends T> scalar) {}
}
