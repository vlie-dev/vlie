package com.example;

import java.util.function.Supplier;
import java.util.function.ToDoubleFunction;

/** A subinterface of `Meter` declaring its own static `builder` overloads. */
public interface Gauge extends Meter {
    static <T> Gauge builder(String name, T obj, ToDoubleFunction<T> f) {
        return null;
    }

    static Gauge builder(String name, Supplier<Number> f) {
        return null;
    }
}
