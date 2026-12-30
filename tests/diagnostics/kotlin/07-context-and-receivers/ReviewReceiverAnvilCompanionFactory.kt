//! verdict: kotlinc 2.5.0 accept h=f61bb9efd04cd0ba
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.io.File

class RootProject {
    fun buildFile(content: String) {}
    fun settingsFile(content: String) {}
}
class DslLanguage
fun rootProject(path: File, dslLanguage: DslLanguage, action: RootProject.() -> Unit): RootProject = RootProject().apply(action)
interface Factory<T> { fun create(path: File): T }
open class Base(val rootProject: RootProject)
class Environment(rootProject: RootProject) : Base(rootProject) {
    companion object : Factory<Environment> {
        private val dslLanguage = DslLanguage()
        override fun create(path: File): Environment = Environment(
            rootProject = rootProject(path = path, dslLanguage = dslLanguage) {
                buildFile("build")
                settingsFile("settings")
            }
        )
    }
}
