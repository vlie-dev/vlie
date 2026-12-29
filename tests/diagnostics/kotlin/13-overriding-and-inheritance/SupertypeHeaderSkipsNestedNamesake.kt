//! expect: none
package example

interface Browser {
    fun navigateTo(url: String)
}

class WebBrowser : Browser {
    override fun navigateTo(url: String) {
        println(url)
    }

    private enum class Browser { firefox }
}
