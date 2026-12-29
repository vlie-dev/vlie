//! tests: J08001 method-reference-bounds-no-bare-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3643a398f811211b
// A method reference passed where the diamond's constructor takes its bare
// `V` has no type of its own (JLS 15.13, 18.2.1), so it bounds nothing and
// `V` takes the target's `ConfigSource`, as caffeine's `new
// AtomicReference<>(TypesafeConfigurator::resolveConfig)` does.
import java.net.URI;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Supplier;

interface ConfigSource {
    String get(URI uri, ClassLoader loader);
}

class Probe {
    static String resolve(URI uri, ClassLoader loader) {
        return "";
    }

    static String make() {
        return "";
    }

    static final AtomicReference<ConfigSource> source = new AtomicReference<>(Probe::resolve);
    static final AtomicReference<Supplier<String>> supplier = new AtomicReference<>(Probe::make);
    static final AtomicReference<ConfigSource> lambda = new AtomicReference<>((uri, loader) -> "");
}
