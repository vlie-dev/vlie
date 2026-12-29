//! verdict: javac 27.0.1.1 reject h=af9fc2b9a06267fc compiler.err.bad.functional.intf.anno.1(compiler.misc.not.a.functional.intf.1,-)@46:5
// Substituted inherited default methods satisfy an inherited abstract method
// across diamond superinterfaces, leaving the remaining abstract method as the
// single functional descriptor.
class FunctionalInterfaceSubstitutedDefault {
    interface Completion<T> {
        void complete(T value);
    }

    interface FunctionShape<T, R> {
        void finish(T value, Completion<R> callback);
    }

    interface ConsumerShape<T> extends FunctionShape<T, Void> {}

    interface SupplierShape<T> extends FunctionShape<Void, T> {
        void finish(Completion<T> callback);

        @Override
        default void finish(Void value, Completion<T> callback) {
            finish(callback);
        }
    }

    @FunctionalInterface
    interface RunnableShape extends SupplierShape<Void>, ConsumerShape<Void> {
        static RunnableShape create() {
            return c -> c.complete(null);
        }

        default RunnableShape thenRun(RunnableShape next) {
            return c -> next.finish(c);
        }
    }

    static void run(RunnableShape action) {}

    static void callSite() {
        run(c -> c.complete(null));
    }

    interface TwoAbstracts extends FunctionShape<Void, Void> {
        void finish(Completion<Void> callback);
    }

    @FunctionalInterface //~ J15011
    interface BadNotFunctional extends TwoAbstracts {}
}
