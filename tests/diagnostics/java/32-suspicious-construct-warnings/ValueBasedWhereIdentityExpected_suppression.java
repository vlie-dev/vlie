//! release: 25
//! tests: J32006 suppressed-outside-declaration
//! verdict: javac 25.0.5 accept h=d1e046874fc81822 compiler.warn.attempt.to.use.value.based.where.identity.expected@8:18 compiler.warn.attempt.to.use.value.based.where.identity.expected@12:18 compiler.warn.attempt.to.use.value.based.where.identity.expected@19:63 compiler.warn.attempt.to.use.value.based.where.identity.expected@22:22 compiler.warn.attempt.to.use.value.based.where.identity.expected@24:9
import java.lang.ref.WeakReference;

class Suppression {
    @SuppressWarnings("identity")
    WeakReference<Integer> field;
    //~^ J32006 suppressed-outside-declaration

    @SuppressWarnings("identity")
    WeakReference<Integer> result(Integer boxed) {
    //~^ J32006 suppressed-outside-declaration
        WeakReference<Integer> local = null;
        new WeakReference<Integer>(boxed);
        return null;
    }

    void parameter(@SuppressWarnings("identity") WeakReference<Integer> p) {
    //~^ J32006 suppressed-outside-declaration
        @SuppressWarnings("identity")
        WeakReference<Integer> local = null;
        //~^ J32006 suppressed-outside-declaration
        @SuppressWarnings("synchronization")
        //~^ J32006 suppressed-outside-declaration
        var inferred = new WeakReference<>(Integer.valueOf(1));
    }

    @SuppressWarnings("synchronization")
    static class Quiet extends WeakReference<Integer> {
        Quiet() {
            super(null);
        }

        WeakReference<Integer> member;

        <T extends WeakReference<Integer>> void method() {
        }
    }

    @SuppressWarnings("identity")
    static class QuietParameter<T extends WeakReference<Integer>> {
    }
}
