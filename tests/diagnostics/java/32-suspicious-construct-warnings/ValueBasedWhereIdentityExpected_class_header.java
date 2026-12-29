//! tests: J32006 written-class-header
//! verdict: javac 27.0.1.1 accept h=4fa45fbfe505a0ec compiler.warn.attempt.to.use.value.based.where.identity.expected@5:14 compiler.warn.attempt.to.use.value.based.where.identity.expected@7:5 compiler.warn.attempt.to.use.value.based.where.identity.expected@10:6 compiler.warn.attempt.to.use.value.based.where.identity.expected@14:35 compiler.warn.attempt.to.use.value.based.where.identity.expected@18:43 compiler.warn.attempt.to.use.value.based.where.identity.expected@28:47 compiler.warn.attempt.to.use.value.based.where.identity.expected@32:38
import java.lang.ref.WeakReference;

class Header<T extends WeakReference<Integer>> {
//~^ J32006 written-class-header
    T throughBound;
    //~^ J32006 written-class-header

    <M extends WeakReference<Integer>> void method() {
    //~^ J32006 written-class-header
    }

    <U extends Object & Comparable<WeakReference<Integer>>> void intersection() {
    //~^ J32006 written-class-header
    }

    static class Sub extends WeakReference<Integer> {
    //~^ J32006 written-class-header
        Sub() {
            super(null);
        }
    }

    interface Holder<V> {
    }

    static class Implementor implements Holder<WeakReference<Integer>> {
    //~^ J32006 written-class-header
    }

    interface Extender extends Holder<WeakReference<Integer>> {
    //~^ J32006 written-class-header
    }
}
