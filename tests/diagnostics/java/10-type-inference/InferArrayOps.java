//! expect: none
//! verdict: javac 27.0.1.1 accept h=9cbd4b186dc73098
class ArrayOps {
    void m() {
        int[] arr = new int[3];
        int[] init = {1, 2, 3};
        int x = arr[0];
        int y = init[1];
    }
}
