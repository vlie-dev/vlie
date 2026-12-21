package com.example;

public class Dog extends Animal implements Swimmer {
    public Dog(String name) {
        super(name);
    }

    @Override
    public String sound() {
        return "woof";
    }

    @Override
    public void swim() {
    }
}
