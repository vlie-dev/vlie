//! tests: J11006 rigid-enclosing-type-param-functional-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b40b3ca92f31aa97
interface Scalar<T> {
    T value();
}
class Repeated<T> {
    Repeated(int n, T item) {
        this(n, () -> item);
    }
    Repeated(int n, Scalar<? extends T> scalar) {}
}
