package com.example;

/** An interface whose static method its subinterfaces don't inherit. */
public interface Meter {
    static Meter builder(String name, String type, Iterable<String> measurements) {
        return null;
    }
}
