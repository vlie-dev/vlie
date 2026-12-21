package org.vlie.corpus;

import java.io.IOException;
import java.io.Reader;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;

@SuppressWarnings({"unchecked", "rawtypes"})
public abstract class Worker<T extends Comparable<T>> implements Runnable, AutoCloseable {

    enum State {
        IDLE,
        RUNNING("busy"),
        DONE;

        private final String label;

        State() {
            this("free");
        }

        State(String label) {
            this.label = label;
        }
    }

    private static final int LIMIT = 10;
    protected final List<T> items = new ArrayList<>();
    private volatile State state = State.IDLE;
    private final AtomicInteger count = new AtomicInteger();

    @FunctionalInterface
    interface Step<T> {
        T apply(T input) throws IOException;
    }

    protected abstract void handle(T item) throws IOException;

    @Override
    public void run() {
        state = State.RUNNING;
        outer:
        for (int i = 0; i < items.size(); i++) {
            T item = items.get(i);
            try {
                handle(item);
            } catch (IOException | RuntimeException e) {
                if (count.incrementAndGet() > LIMIT) {
                    break outer;
                }
                continue;
            } finally {
                state = i == items.size() - 1 ? State.DONE : State.RUNNING;
            }
        }
    }

    public static long lines(Path path) throws IOException {
        try (Reader reader = Files.newBufferedReader(path)) {
            long lines = 0;
            int c;
            while ((c = reader.read()) != -1) {
                if (c == '\n') lines++;
            }
            return lines;
        }
    }

    @Override
    public void close() {
        synchronized (this) {
            items.clear();
        }
        Object o = items;
        if (o instanceof List<?> list && !list.isEmpty()) {
            assert false : "cleared";
        }
        int[][] grid = new int[3][];
        Runnable r = () -> System.out.println(grid.length);
        r.run();
    }
}
