//! expect: none
//! verdict: javac 27.0.1.1 accept h=c4d4a3f894fd9a46
package test;

class Animal {
}

class Dog extends Animal {
    void bark() {
    }
}

class InstanceofPatternBinding {
    void check(Animal a) {
        if (a instanceof Dog d) {
            d.bark();
        }
    }
}
