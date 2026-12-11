Linux and Windows installers bundle the ONNX CPU runtime here. Run
node scripts/fetch-onnxruntime.mjs before bundling. Model-based features load the runtime
on demand; it is not required for the DAW to start.
