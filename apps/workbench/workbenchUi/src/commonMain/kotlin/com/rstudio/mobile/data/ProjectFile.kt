package com.rstudio.mobile.data

data class ProjectFile(
    val uri: String,
    val name: String,
    val relativePath: String,
    val localPath: String,
    val mimeType: String?,
    val isDirectory: Boolean,
    val size: Long,
)
