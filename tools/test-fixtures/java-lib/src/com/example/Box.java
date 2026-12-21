package com.example;

import java.io.IOException;
import java.util.List;

/**
 * A class whose members carry the facts the class-file reader must keep: a
 * field typed by its generic signature, constructors of different access,
 * and thrown types declared in the descriptor's `Exceptions` attribute and
 * in a generic signature.
 */
public class Box<T> {
    public List<T> items;

    /** A private field, which no code outside `Box` can read. */
    private int secret;

    /** A package-private field, which no code outside `com.example` can read. */
    int shared;

    protected Box() {}

    private Box(int size) {}

    public Box(T first) throws IOException {}

    public <E extends Exception> void run() throws E, IOException {}

    public void close() throws IOException {}

    /** A member type whose access only the `InnerClasses` attribute records. */
    protected static class Lid {}

    /** A private member type, which no code outside `Box` can name. */
    private static class Seal {
        public static int count;
    }

    /** Its lambda body compiles to a private synthetic method the reader drops. */
    public Runnable task() {
        return () -> items.clear();
    }
}
