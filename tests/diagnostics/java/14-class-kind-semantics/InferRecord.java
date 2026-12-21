//! expect: none
//! verdict: javac 25.0.5 accept h=55b524850fdf2271
package test;

record Point(int x, int y) {
}

class Main {
    void m() {
        Point p = new Point(1, 2);
        int x = p.x();
        int y = p.y();
    }
}
