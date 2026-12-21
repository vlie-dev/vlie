//! expect: none
//! verdict: javac 25.0.5 accept h=da94cfa416b24794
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
