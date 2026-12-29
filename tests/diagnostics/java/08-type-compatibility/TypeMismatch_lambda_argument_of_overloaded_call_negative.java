//! tests: J08001 lambda-argument-of-overloaded-call-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c9e7202edf1b270c
// Lambda arguments of overloaded and variable-arity JDK and local methods
// and constructors, attributed against the member selected: each body's
// parameters have the selected function type's parameter types.
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.concurrent.Callable;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import java.util.function.Supplier;
import java.util.stream.Stream;

class Selected {
    interface Step { void run(String r) throws Throwable; }

    interface Step2<T extends java.io.Serializable> { T run(String r) throws Throwable; }

    static class Both {
        void then(Step... steps) { }

        <T extends java.io.Serializable> T then(Step2<T> step) { return null; }
    }

    static class Box<T> {
        Box(Consumer<T> c) { }

        Box(String name) { }
    }

    static class Logger {
        static void log(String s) { }

        static void log(Supplier<String> s) { }
    }

    static void varargs(Runnable... rs) { }

    @SafeVarargs
    static void mixed(String name, Consumer<String>... cs) { }

    void m(ExecutorService ex, List<String> list, Map<String, Integer> map) throws Exception {
        Future<?> f = ex.submit(() -> { System.out.println("x"); });
        Future<String> g = ex.submit(() -> { return "a"; });
        Future<String> h = ex.submit(() -> "a");
        ex.execute(() -> { int x = 1; });
        new Both().then(r -> { int n = r.length(); });
        String s = new Both().then(r -> r + "x");
        varargs(() -> { }, () -> System.out.println());
        mixed("n", x -> x.length(), x -> { });
        list.forEach(x -> { int n = x.length(); });
        map.forEach((k, v) -> { int n = k.length() + v; });
        map.computeIfAbsent("k", k -> k.length());
        list.removeIf(x -> x.isEmpty());
        list.sort((a, b) -> a.compareTo(b));
        Collections.sort(list, (a, b) -> b.compareTo(a));
        new Thread(() -> { }).start();
        new Thread(() -> { }, "name");
        Box<String> diamond = new Box<>(x -> { int n = x.length(); });
        new Box<String>(x -> { int n = x.length(); });
        CompletableFuture.runAsync(() -> { }).thenRun(() -> { });
        CompletableFuture.supplyAsync(() -> "x").thenAccept(v -> { int n = v.length(); });
        Optional.of("x").ifPresent(v -> { int n = v.length(); });
        Stream.of("a").forEach(v -> { int n = v.length(); });
        Executors.newSingleThreadExecutor().submit(() -> { throw new IllegalStateException(); });
        Callable<Integer> c = () -> 1;
        Comparator<String> cmp = Comparator.comparing(x -> x.length());
        list.iterator().forEachRemaining(x -> { int n = x.length(); });
        Arrays.asList(1, 2).forEach(i -> { int n = i + 1; });
        ScheduledExecutorService ses = Executors.newScheduledThreadPool(1);
        ses.schedule(() -> { }, 1, TimeUnit.SECONDS);
        ses.schedule(() -> "x", 1, TimeUnit.SECONDS);
        ThreadLocal<String> local = ThreadLocal.withInitial(() -> "x");
        Logger.log(() -> "lazy");
        Logger.log("plain");
    }

    static String notBlank(String value, String message) { return value; }

    static String notBlank(String value, Supplier<String> message) { return value; }

    // The receiver is a type variable whose bound gives `forEach` its
    // parameter, which the lambda takes as `Consumer<? super String>`.
    static <T extends java.util.Collection<String>> T noBlanks(T collection, String message) {
        collection.forEach(object -> notBlank(object, message));
        return collection;
    }
}
