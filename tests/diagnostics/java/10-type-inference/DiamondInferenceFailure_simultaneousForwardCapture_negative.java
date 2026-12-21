//! tests: J10001 simultaneous-forward-capture-conversion
//! expect: none
//! verdict: javac 25.0.5 accept h=86bd4264135a3b42
class ForwardCapture {
    interface Opts<T> {}
    interface Conn {}
    interface State<O extends Opts<?>, C extends Conn> {}
    interface Provider<G extends State<O, C>, O extends Opts<?>, C extends Conn> {}
    static class Factory<G extends State<O, C>, O extends Opts<?>, C extends Conn> {
        Factory(Provider<G, O, C> p) {}
    }
    Factory<?, ?, ?> make(Provider<?, ?, ?> p) {
        return new Factory<>(p);
    }
}
