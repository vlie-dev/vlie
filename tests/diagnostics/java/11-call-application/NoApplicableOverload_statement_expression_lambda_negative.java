//! tests: J11002 functional-argument-result-shapes
//! expect: none
//! verdict: javac 27.0.1.1 accept h=56c84383413d6354
// An expression lambda whose body is a statement expression, an assignment,
// an increment, an invocation or a creation, is void-compatible (JLS
// 15.27.2), so it takes the overload whose function type returns `void`.
class StatementExpressionLambdas {
    interface Translator<T> { void translateTo(T event, long sequence); }
    interface VarargTranslator<T> { void translateTo(T event, long sequence, Object... args); }
    interface Handler<T> { void onEvent(T event, long sequence, boolean endOfBatch); }
    interface Factory<T> { Object create(T event, long[] sequences); }

    static final class Sink<E> {
        boolean tryPublish(Translator<E> translator) { return true; }
        boolean tryPublish(VarargTranslator<E> translator, Object... args) { return true; }

        @SafeVarargs
        final Sink<E> then(Handler<? super E>... handlers) { return this; }

        @SafeVarargs
        final Sink<E> then(Factory<E>... factories) { return this; }
    }

    static class Event {
        long value;
        int count;
        Object a;
        Object b;
    }

    void use(Sink<Event> sink) {
        sink.tryPublish((event, sequence) -> event.value = sequence);
        sink.tryPublish((event, sequence) -> event.count++);
        sink.tryPublish((event, sequence) -> --event.count);
        sink.tryPublish((event, sequence) -> event.value += sequence);
        sink.tryPublish((event, sequence) -> new Object());
        sink.then((event, sequence, endOfBatch) -> event.b = event.a)
            .then((event, sequence, endOfBatch) -> event.a = event.b);
    }
}
