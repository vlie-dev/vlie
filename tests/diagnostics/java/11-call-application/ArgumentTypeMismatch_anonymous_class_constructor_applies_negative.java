//! tests: J11003 anonymous-class-constructor-applies
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b16703c80b4f731e
// ===== file: lib/Base.java =====
package lib;

public abstract class Base<T> {
    protected Base(T seed) {
    }

    protected Base(String name, int size) {
    }

    public abstract T next();
}
// ===== file: app/Use.java =====
package app;

import java.util.ArrayList;
import java.util.List;
import lib.Base;

class Use {
    void run() {
        Base<Integer> a = new Base<Integer>(1) {
            public Integer next() {
                return 1;
            }
        };
        Base<String> b = new Base<String>("n", 2) {
            public String next() {
                return "";
            }
        };
        Runnable r = new Runnable() {
            public void run() {
            }
        };
        List<String> list = new ArrayList<String>(4) {};
        Thread t = new Thread("worker") {};
    }
}
