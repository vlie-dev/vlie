// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A source of tests/fixtures/library-kinds.jar, compiled with
// `javac -g:none --release 17 Kinds.java`, so no parameter has a name.
package lib.java;

import java.io.IOException;
import java.util.List;
import java.util.Map;

public abstract class Kinds<T extends Number & Runnable, U> extends Base<String>
        implements java.io.Serializable, Comparable<Kinds<T, U>> {
    public static final int LIMIT = 3;
    protected volatile long stamp;
    transient U cache;
    @Deprecated private static int secret;

    protected Kinds(int size) throws IOException {}

    private <N> Kinds(N only, List<U> rest) {}

    public <X extends Exception> List<? super X> find(Map<String, ? extends T>[] maps, int count)
            throws X, IOException {
        return null;
    }

    public static synchronized void start() {}

    @Deprecated protected abstract String describe(List<?> any);

    public final boolean done() {
        return true;
    }

    private void hidden() {}

    enum Level {
        LOW,
        @Deprecated HIGH
    }

    protected record Point(int x, List<String> names) implements Runnable {
        public void run() {}
    }

    private @interface Mark {
        String note() default "";

        Class<?>[] types();
    }

    public sealed interface Shape extends Runnable, Cloneable permits Round {
        int SIDES = 0;

        int area();

        default int twice() {
            return 2;
        }

        static void make() {}
    }

    static final class Round implements Shape {
        public int area() {
            return 1;
        }

        public void run() {}
    }

    @Deprecated class Inner {}

    Object anonymous() {
        class Local {}
        return new Object() {};
    }
}

class Base<B> {}
