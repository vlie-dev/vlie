//! varies: BMP character and unicode escape before import
//! verdict: javac 27.0.1.1 reject h=e3753bbb7eb23e2d compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:33
package example;

import java.util.List;
import static java.lang.Math.max;
import java.io.*;
/* 😀 \u0041 */ import java.util.Missing;
//~^ J03001 missing-type-in-jdk-package

class C {
    List<File> files;
    int size() { return max(0, files.size()); }
}
