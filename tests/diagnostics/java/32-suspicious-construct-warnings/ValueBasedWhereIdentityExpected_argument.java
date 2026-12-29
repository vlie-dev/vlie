//! tests: J32006 argument-to-identity-parameter
//! verdict: javac 27.0.1.1 accept h=ed080bcad4a0e278 compiler.warn.attempt.to.use.value.based.where.identity.expected@12:35 compiler.warn.attempt.to.use.value.based.where.identity.expected@14:35 compiler.warn.attempt.to.use.value.based.where.identity.expected@16:47 compiler.warn.attempt.to.use.value.based.where.identity.expected@18:26 compiler.warn.attempt.to.use.value.based.where.identity.expected@20:35 compiler.warn.attempt.to.use.value.based.where.identity.expected@22:37 compiler.warn.attempt.to.use.value.based.where.identity.expected@24:50 compiler.warn.attempt.to.use.value.based.where.identity.expected@26:50 compiler.warn.attempt.to.use.value.based.where.identity.expected@28:35 compiler.warn.attempt.to.use.value.based.where.identity.expected@30:26 compiler.warn.attempt.to.use.value.based.where.identity.expected@30:26 compiler.warn.attempt.to.use.value.based.where.identity.expected@30:36 compiler.warn.attempt.to.use.value.based.where.identity.expected@30:43 compiler.warn.attempt.to.use.value.based.where.identity.expected@39:19
import java.lang.ref.Cleaner;
import java.lang.ref.WeakReference;
import java.util.Optional;
import java.util.WeakHashMap;

class Arguments {
    Integer field;

    void body(Integer boxed, boolean c, Number n, Optional<String> name, Cleaner cleaner, Runnable r) {
        new WeakReference<Object>(boxed);
        //~^ J32006 argument-to-identity-parameter
        new WeakReference<Object>(name);
        //~^ J32006 argument-to-identity-parameter
        new WeakHashMap<Object, String>().put(boxed, "x");
        //~^ J32006 argument-to-identity-parameter
        cleaner.register(boxed, r);
        //~^ J32006 argument-to-identity-parameter
        new WeakReference<Object>((boxed));
        //~^ J32006 argument-to-identity-parameter
        new WeakReference<Object>(c ? boxed : boxed);
        //~^ J32006 argument-to-identity-parameter
        new WeakReference<Object>(Integer.valueOf(1));
        //~^ J32006 argument-to-identity-parameter
        new WeakReference<Object>(new Arguments().field);
        //~^ J32006 argument-to-identity-parameter
        new WeakReference<Object>((Integer) n);
        //~^ J32006 argument-to-identity-parameter
        new WeakReference<Integer>(boxed) {};
        //~^ J32006 written-expression-type
        //~^^ J32006 written-expression-type
        //~^^^ J32006 argument-to-identity-parameter
        //~^^^^ J32006 argument-to-identity-parameter
    }

    static class Sub extends WeakReference<Object> {
        Sub(Integer i) {
            super(i);
            //~^ J32006 argument-to-identity-parameter
        }
    }
}
