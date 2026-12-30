// ===== file: p/Source.kt =====
@file:JvmName("Api")
package p

@JvmName("renamed")
fun original(): Int = 1
var count: Int = 0
@get:JvmName("readSize")
@set:JvmName("writeSize")
var size: Int = 0
// ===== file: p/Use.java =====
package p;

class Use {
    int f() {
        Api.setCount(2);
        Api.writeSize(3);
        return Api.renamed() + Api.getCount() + Api.readSize();
    }
}
