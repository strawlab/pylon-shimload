/* A stand-in for a runtime DLL imported by the shim. */
typedef struct pylon_shim_api pylon_shim_api;
__declspec(dllexport) const pylon_shim_api *fixture_api(void) { return 0; }
