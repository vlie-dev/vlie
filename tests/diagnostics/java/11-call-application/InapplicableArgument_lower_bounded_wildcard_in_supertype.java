//! tests: J11003 lower-bounded-wildcard-in-supertype
//! verdict: javac 27.0.1.1 reject h=937afceb913ec3c4 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:16
import java.util.concurrent.Callable;

interface Materializable {}

class Work implements Callable<Callable<? super Materializable>> {
    public Callable<? super Materializable> call() {
        return null;
    }
}

class Dispatcher {
    void accept(Callable<? extends Callable<? extends Materializable>> work) {}

    void run() {
        accept(new Work());
//             ^^^^^^^^^^ J11003 lower-bounded-wildcard-in-supertype
    }
}
