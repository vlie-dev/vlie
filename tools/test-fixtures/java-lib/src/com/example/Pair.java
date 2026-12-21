package com.example;

/**
 * A generic class with an inner class, whose field's `Signature` names the
 * inner class as a `.Node` suffix after the outer class's arguments.
 */
public class Pair<T> {
    /** An inner class with type parameters of its own. */
    public class Node<U> {
        public U value() {
            return null;
        }

        /** Typed by the outer class's type parameter. */
        public T first() {
            return null;
        }
    }

    public Pair<String>.Node<Integer> node;
}
