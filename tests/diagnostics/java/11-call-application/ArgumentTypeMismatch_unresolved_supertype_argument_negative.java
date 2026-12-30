//! tests: J11003 unresolved-supertype-argument
//! verdict: javac 27.0.1.1 reject h=aa304a52d719814f compiler.err.cant.resolve(-,kindname.class)@11:45 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@14:24
package app;

interface Consumer<T> {
    void accept(T t);
}

// `Missing` names no type, so the class is a `Consumer` of an unknown type,
// which javac reports only where the name is written, never at the call.
final class TakeMissing implements Consumer<Missing> {
    //~^ J06007
    @Override
    public void accept(Missing m) {}
    //~^ J06007
}

class Use {
    static void accept(Consumer<? super String> onNext) {}

    static void run() {
        accept(new TakeMissing());
    }
}
