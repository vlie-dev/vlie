//! expect: none
//! verdict: javac 27.0.1.1 accept h=38e574aa570af405
package test;

class Sound {
}

class Animal {
    Sound noise;

    Sound sound() {
        return noise;
    }
}

class Dog extends Animal {
    void m() {
        Dog dog = new Dog();
        Sound s = dog.sound();
        Sound n = dog.noise;
    }
}
