//! tests: J08001 raw-supertype
//! expect: none
//! verdict: javac 25.0.5 accept h=d9e7dafeb001f7dc
import java.util.List;
import java.util.concurrent.Callable;

class Either<L, R> {}

class Right<T> extends Either {}

@SuppressWarnings("rawtypes")
class Load implements Callable {
    public Object call() {
        return null;
    }
}

class Use {
    @SuppressWarnings("unchecked")
    void run() {
        Either<String, String> e = new Right<String>();
        Callable<List<String>> c = new Load();
    }
}
