//! verdict: javac 27.0.1.1 reject h=2533fb5710c48758 compiler.err.ref.ambiguous@32:17
package io.lettuce.core;

// Calling an overridden method inside an enum constant body resolves
// unambiguously to the constant's override, including nested parameter types.
class EnumConstantOverrideCall {
    static class Subscription<T> {}

    enum State {
        DEMAND {
            @Override
            void onDataAvailable(Subscription<?> sub) {}

            @Override
            void request(Subscription<?> sub, long n) {
                onDataAvailable(sub);
            }
        };

        void onDataAvailable(Subscription<?> sub) {}

        abstract void request(Subscription<?> sub, long n);
    }

    interface A {}
    interface B {}
    static class AB implements A, B {}

    enum AmbiguousState {
        ONE {
            void call(AB ab) {
                amb(ab); //~ J11006
            }
        };

        void amb(A a) {}
        void amb(B b) {}
    }
}
