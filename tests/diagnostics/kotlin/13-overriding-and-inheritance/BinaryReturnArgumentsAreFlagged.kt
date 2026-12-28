//! tests: K13007 binary-mapped-arguments
//! verdict: kotlinc 2.4.20 reject h=547fb548a6b48075 RETURN_TYPE_MISMATCH_ON_OVERRIDE@20:40 RETURN_TYPE_MISMATCH_ON_OVERRIDE@22:49
// A Java collection return keeps its type arguments.
import java.nio.file.FileStore
import java.nio.file.FileSystem
import java.nio.file.Path

abstract class Same : FileSystem() {
    override fun getRootDirectories(): Iterable<Path> = TODO()
    override fun getFileStores(): MutableIterable<FileStore> = TODO()
    override fun supportedFileAttributeViews(): Set<String> = TODO()
}

abstract class Narrower : FileSystem() {
    override fun getRootDirectories(): List<Path> = TODO()
    override fun supportedFileAttributeViews(): MutableSet<String> = TODO()
}

abstract class Other : FileSystem() {
    override fun getRootDirectories(): Iterable<Int> = TODO()
//               ^^^^^^^^^^^^^^^^^^ K13007
    override fun supportedFileAttributeViews(): Set<Int> = TODO()
//               ^^^^^^^^^^^^^^^^^^^^^^^^^^^ K13007
}
