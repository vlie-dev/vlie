//! enable: J50003
//! verdict: javac 27.0.1.1 accept h=3f562fca047408fa
// A value every path overwrites or abandons before a read.
class DeadStore_overwritten {
    int assignmentInInitializer() {
        int x;
        int y = x = 1;
             // ^ J50003 overwritten-before-read
        x = 2;
        return x + y;
    }

    int initializerFromAssignment() {
        int x;
        int y = x = 1;
             // ^^^^^ J50003 overwritten-before-read
        y = 2;
        return x + y;
    }

    int initializer(boolean c) {
        int x = 0;
        //      ^ J50003 overwritten-before-read
        if (c) {
            x = 1;
        } else {
            x = 2;
        }
        return x;
    }

    int assignment(int n) {
        int y = n;
        y = y + 1;
     // ^ J50003 overwritten-before-read
        y = 5;
     // ^ J50003 overwritten-before-read
        y = 6;
        return y;
    }

    int lastWrite(int n) {
        int z = n;
        int r = z;
        z++;
     // ^ J50003 never-read-after
        return r;
    }
}
