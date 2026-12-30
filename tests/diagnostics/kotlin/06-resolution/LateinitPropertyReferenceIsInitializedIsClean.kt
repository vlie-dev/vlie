//! expect: none
//! verdict: kotlinc 2.4.20 accept h=31d418b77c37ad09
class Bucket(val name: String)

data class Declaration(val id: String) {
    private lateinit var _bucket: Bucket

    fun bucket(): Bucket {
        if (!::_bucket.isInitialized) {
            _bucket = Bucket(id)
        }
        return _bucket
    }
}

class Project(val path: String)
class Helper(val owner: String)

class Plugin {
    private lateinit var helper: Helper

    private fun Project.configure(block: (Helper) -> Unit) {
        if (!::helper.isInitialized) {
            helper = Helper(path)
        }
        block(helper)
    }

    fun apply(project: Project) {
        project.configure {}
    }
}
