//! tests: J08032 variables
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bba25c189d164c80
class Counters {
    int count;
    int[] slots = new int[2];

    void run(int x) {
        (x) = 1;
        x += 2;
        this.count++;
        --slots[0];
        (slots)[1] = 3;
        count = x = 4;
    }
}
