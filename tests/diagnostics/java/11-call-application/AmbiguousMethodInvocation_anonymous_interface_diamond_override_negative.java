//! tests: J11006 anonymous-interface-diamond-override
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7c13e0fbbc856e39
interface Subscriber<T> {
    void onNext(T item);
}

interface CoreSubscriber<T> extends Subscriber<T> {
}

interface Publisher<T> {
    void subscribe(Subscriber<? super T> subscriber);
}

interface CorePublisher<T> extends Publisher<T> {
    void subscribe(CoreSubscriber<? super T> subscriber);
}

// Condition: the diamond of an anonymous class implementing an interface
// infers the interface's arguments from the creation's target (JLS 15.9.3),
// so the anonymous class's `subscribe` overrides override the interface's
// and the unqualified call has one most specific method.
final class Propagation {
    static <T> Publisher<T> propagate(CorePublisher<T> actual) {
        return new CorePublisher<>() {
            @Override
            public void subscribe(CoreSubscriber<? super T> subscriber) {
                actual.subscribe(subscriber);
            }

            @Override
            public void subscribe(Subscriber<? super T> subscriber) {
                if (subscriber instanceof CoreSubscriber<? super T> core) {
                    subscribe(core);
                }
            }
        };
    }

    static CorePublisher<String> local(CoreSubscriber<? super String> given) {
        CorePublisher<String> publisher = new CorePublisher<>() {
            @Override
            public void subscribe(CoreSubscriber<? super String> subscriber) {
            }

            @Override
            public void subscribe(Subscriber<? super String> subscriber) {
                subscribe(given);
            }
        };
        return publisher;
    }
}
