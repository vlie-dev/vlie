//! tests: J11001 receiver-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e7697028933e3e40
// A receiver parameter is no formal parameter (JLS 8.4), so a call passes no
// argument for it.
class Box {
    int area(Box this, int width, long height) { return (int) (width * height); }

    int use() { return area(1, 2L) + this.area(3, 4L); }

    class Lid {
        Lid(Box Box.this, int size) {}
    }

    Lid cover() { return new Lid(1); }
}
