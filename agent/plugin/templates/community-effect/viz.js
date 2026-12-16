// Isolated Canvas2D visualizer for Warm Drive (runs inside sandboxed Blob Worker).
registerViz({
  update(fx, frame) {
    const drive = Number(fx?.params?.drive ?? 0.35);
    const peak = Number(frame?.meters?.[0] ?? 0);
    return { drive, peak };
  },
  draw(g, W, H, fx, frame, extra) {
    const plate = extra?.tokens?.plate || '#1c2026';
    const ink = extra?.tokens?.ink || '#e8edf5';
    const accent = extra?.tokens?.accent || '#f59e0b';
    const driveNorm = Number(fx?.params?.drive ?? 0.35);
    const drive = 1 + driveNorm * 9;
    const peak = Math.max(0, Math.min(1, Number(frame?.meters?.[0] ?? 0)));

    g.clearRect(0, 0, W, H);
    g.fillStyle = plate;
    g.fillRect(0, 0, W, H);

    // Subtle center crosshair
    g.strokeStyle = 'rgba(255,255,255,0.12)';
    g.lineWidth = 1;
    g.beginPath();
    g.moveTo(0, H / 2);
    g.lineTo(W, H / 2);
    g.moveTo(W / 2, 0);
    g.lineTo(W / 2, H);
    g.stroke();

    // Transfer curve: y = (x * drive) / (1 + |x * drive|)
    g.strokeStyle = accent;
    g.lineWidth = 2;
    g.beginPath();
    const steps = 64;
    for (let i = 0; i <= steps; i++) {
      const xNorm = (i / steps) * 2 - 1;
      const v = xNorm * drive;
      const yNorm = v / (1 + Math.abs(v));
      const px = (i / steps) * W;
      const py = H * 0.5 - yNorm * (H * 0.42);
      if (i === 0) g.moveTo(px, py);
      else g.lineTo(px, py);
    }
    g.stroke();

    // Output peak bar at bottom
    const barW = Math.round(W * peak);
    g.fillStyle = accent;
    g.fillRect(0, H - 4, barW, 4);

    // Minimal label
    g.fillStyle = ink;
    g.font = '11px monospace';
    g.fillText(`DRV ${Math.round(driveNorm * 100)}%`, 8, 16);
  },
});
