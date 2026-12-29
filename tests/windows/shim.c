typedef struct pylon_shim_api pylon_shim_api;
__declspec(dllimport) const pylon_shim_api *fixture_api(void);

/* NullApi means Windows loaded both DLLs and Rust called the entry point. */
__declspec(dllexport) const pylon_shim_api *pylon_shim_get_api(void) { return fixture_api(); }
