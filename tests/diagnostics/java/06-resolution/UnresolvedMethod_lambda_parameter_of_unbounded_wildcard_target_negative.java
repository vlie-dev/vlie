//! tests: J06005 lambda-parameter-of-unbounded-wildcard-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4a954904c150d546
// spring's `(SessionAwareMessageListener<?>) (message, session) -> ...`: the
// function type of a functional interface parameterized by `?` takes the
// type parameter's declared bound for it (JLS 9.9), so `message` is a
// `CharSequence` here, and an unbounded one stays an `Object`.
interface Listener<M extends CharSequence> {
    void onMessage(M message, Object session);
}

interface Plain<M> {
    void onMessage(M message);
}

class Container {
    void setMessageListener(Object listener) {}

    void m() {
        setMessageListener((Listener<?>) (message, session) -> {
            int n = message.length();
        });
        Listener<?> direct = (message, session) -> message.length();
        Plain<?> plain = message -> message.hashCode();
    }
}
