//! tests: J32001 lock-of-value-based-type
//! verdict: javac 27.0.1.1 accept h=4f7b83fc5c1e0715 compiler.warn.attempt.to.synchronize.on.instance.of.value.based.class@8:9 compiler.warn.attempt.to.synchronize.on.instance.of.value.based.class@11:9 compiler.warn.attempt.to.synchronize.on.instance.of.value.based.class@14:9
import java.time.LocalDate;
import java.util.Optional;

class Locks {
    void run(Integer count, LocalDate day, Optional<String> name) {
        synchronized (count) {
        //~^ J32001 lock-of-value-based-type
        }
        synchronized (day) {
        //~^ J32001 lock-of-value-based-type
        }
        synchronized (name) {
        //~^ J32001 lock-of-value-based-type
        }
    }
}
