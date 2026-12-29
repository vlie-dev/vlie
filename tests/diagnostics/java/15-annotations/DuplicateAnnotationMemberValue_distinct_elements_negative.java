//! tests: J15012 each-element-once
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d9825854e5636e20
@interface Range {
    int min();

    int max();
}

@Range(min = 1, max = 2)
class Bounded {}
