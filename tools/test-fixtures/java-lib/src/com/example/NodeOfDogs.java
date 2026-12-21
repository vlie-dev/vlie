package com.example;

/**
 * A class whose superclass is an inner class named through its enclosing
 * type, so its `Signature` writes `Lcom/example/Pair<Lcom/example/Animal;>.Node<Lcom/example/Dog;>;`.
 */
public class NodeOfDogs extends Pair<Animal>.Node<Dog> {
    public NodeOfDogs(Pair<Animal> pair) {
        pair.super();
    }
}
