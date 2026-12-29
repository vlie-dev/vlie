//! expect: none
//! verdict: javac 27.0.1.1 accept h=52da1ea7962a0574
class CompoundAssign {
    void m() {
        int x = 0;
        x += 1;
        x -= 1;
        x *= 2;
        x /= 2;
        ++x;
        x++;
        --x;
        x--;
    }
}
