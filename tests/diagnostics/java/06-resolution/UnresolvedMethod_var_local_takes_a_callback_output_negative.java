//! tests: J06005 var-local-takes-a-callback-output
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b5a2eacad61a7fce
import java.util.concurrent.Callable;
import java.util.concurrent.atomic.AtomicReference;

interface Matcher<T> {}

interface Response {
    int getStatus();
}

class Probe {
    static <T> T until(Callable<T> condition, Matcher<? super T> matcher) {
        return null;
    }

    static Matcher<Object> notNullValue() {
        return null;
    }

    void await(AtomicReference<Response> responseRef) {
        var response = until(responseRef::get, notNullValue());
        int status = response.getStatus();
    }
}
