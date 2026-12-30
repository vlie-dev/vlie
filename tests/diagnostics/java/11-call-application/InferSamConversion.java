//! expect: none
//! verdict: javac 27.0.1.1 accept h=da94cfa416b24794
package test;

interface Runnable {
    void run();
}

interface Comparator {
    int compare(Object a, Object b);
}

class SamConversion {
    void m() {
        Runnable r = () -> {};
        Comparator c = (a, b) -> 0;
    }
}
