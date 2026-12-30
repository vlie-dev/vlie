//! verdict: kotlinc 2.5.0 accept h=10a6ca1f1e300bc6
//! at: K46001@17:9
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.util.Properties

class RepositoryHandler {
    fun maven(url: String) {}
}
class Project(val tasks: TaskContainer) {
    fun repositories(action: RepositoryHandler.() -> Unit) {}
    fun tasks(action: TaskContainer.() -> Unit) = tasks.action()
}
fun Project.addRepositories(shared: Properties) {
    repositories {
        shared.getProperty("shared.repositories").split(',').forEach { maven(it) }
    }
}

open class Task
class ResourcesTask : Task()
interface Provider<out T> { fun get(): T }
interface TaskProvider<T : Task> : Provider<T>
class TaskContainer {
    fun findByName(name: String): Task? = null
    fun <T : Task> register(name: String, type: Class<T>): TaskProvider<T> = error("")
    fun <T : Task> named(name: String, type: Class<T>): TaskProvider<T> = error("")
}
inline fun <reified T : Task> TaskContainer.named(name: String): TaskProvider<T> = named(name, T::class.java)
inline fun <reified T : Task> TaskContainer.register(name: String): TaskProvider<T> = register(name, T::class.java)
fun Project.applyResources(): ResourcesTask = with(this) {
    var result: ResourcesTask? = null
    tasks {
        val name = "resources"
        fun registerResourceTask(): ResourcesTask {
            findByName(name) ?: register<ResourcesTask>(name)
            return named<ResourcesTask>(name).get()
        }
        result = registerResourceTask()
    }
    result ?: error("")
}

interface Property<T> { fun set(value: T) }
class Publication {
    val publicationName: Property<String> get() = error("")
    val artifactId: Property<String> get() = error("")
    val description: Property<String> get() = error("")
    fun composeOf(action: PublicationContents.() -> Unit) {}
}
class PublicationContents { fun from(component: String) {} }
class PublicationsExtension { fun publication(action: Publication.() -> Unit) {} }
fun Publication.composeOfTaskOutputs(tasks: List<TaskProvider<out Task>>) {}
fun PublicationsExtension.addPublications(artifactId: String, description: String, tasks: List<TaskProvider<out Task>>) {
    publication {
        publicationName.set(artifactId + "Bin")
        this.artifactId.set(artifactId)
        this.description.set(description)
        composeOf { from("shadow") }
    }
    publication {
        publicationName.set(artifactId)
        this.artifactId.set(artifactId)
        this.description.set(description)
        composeOfTaskOutputs(tasks)
    }
}
