/* Python as a program that needs nothing but its own folder, where the libraries of the app are. */
#include <libgen.h>
#include <limits.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#include <Python.h>

int main(int argc, char **argv) {
    char program[PATH_MAX], folder[PATH_MAX], library[PATH_MAX + 16];
    ssize_t length = readlink("/proc/self/exe", program, sizeof program - 1);
    if (length < 0) return 127;
    program[length] = 0;
    strcpy(folder, program);
    strcpy(folder, dirname(folder));
    snprintf(library, sizeof library, "%s/libstdlib.so", folder);

    PyConfig config;
    PyConfig_InitPythonConfig(&config);
    config.user_site_directory = 0;
    config.write_bytecode = 0;
    /* Otherwise it would search for its library and complain that there is none where it was built. */
    config.module_search_paths_set = 1;
    wchar_t *path = NULL;
    PyStatus status = PyConfig_SetBytesArgv(&config, argc, argv);
#define SET(field, value) \
    if (!PyStatus_Exception(status)) status = PyConfig_SetBytesString(&config, &config.field, value)
    SET(executable, program);
    SET(prefix, folder);
    SET(exec_prefix, folder);
    SET(base_prefix, folder);
    SET(base_exec_prefix, folder);
    SET(stdlib_dir, library);
    if (!PyStatus_Exception(status)) status = PyConfig_Read(&config);
    if (!PyStatus_Exception(status)) {
        path = Py_DecodeLocale(library, NULL);
        status = path ? PyWideStringList_Append(&config.module_search_paths, path) : PyStatus_NoMemory();
    }
    if (!PyStatus_Exception(status)) status = Py_InitializeFromConfig(&config);
    PyMem_RawFree(path);
    PyConfig_Clear(&config);
    if (PyStatus_Exception(status)) Py_ExitStatusException(status);
    return Py_RunMain();
}
