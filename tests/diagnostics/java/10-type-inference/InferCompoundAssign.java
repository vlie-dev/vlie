//! expect: none
//! verdict: javac 25.0.5 accept h=52da1ea7962a0574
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
