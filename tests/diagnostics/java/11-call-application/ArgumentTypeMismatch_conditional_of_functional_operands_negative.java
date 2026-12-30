//! tests: J11003 conditional-of-functional-operands
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fa9323dcbf07a3ca
// A conditional with a lambda or method reference operand is a poly
// expression typed by its target when each operand fits it (JLS 15.25.3),
// so `flag ? Probe::direct : () -> direct()` is a `Factory<Executor>` for
// `setExecutorFactory`, as caffeine's
// `setExecutorFactory(flag ? ForkJoinPool::commonPool : () -> Runnable::run)` is.
import java.util.concurrent.Executor;
import java.util.concurrent.ForkJoinPool;

interface Factory<T> {
    T create();
}

class Config {
    void setExecutorFactory(Factory<Executor> factory) {}
}

class Probe {
    static Executor direct() {
        return null;
    }

    void use(Config config, boolean flag) {
        config.setExecutorFactory(flag ? Probe::direct : () -> direct());
        config.setExecutorFactory(flag ? ForkJoinPool::commonPool : () -> Runnable::run);
    }
}
