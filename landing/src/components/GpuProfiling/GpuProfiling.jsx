import './GpuProfiling.css';

const TESTING_STEPS = [
  { time: '0:24', label: 'Ensure compatibility across various screen sizes and usability features', state: 'done' },
  { time: '0:36', label: 'Incorporate accessibility guidelines to enhance user experience', state: 'done' },
  { time: '0:24', label: 'Render in light and dark themes', state: 'done' },
  { time: '0:24', label: 'Test for offline mode', state: 'run' },
  { time: '0:30', label: 'Loading screen improvements', state: 'run' },
  { time: '0:45', label: 'User feedback integration', state: 'run' },
  { time: '1:00', label: 'Sync error handling', state: 'run' },
  { time: '1:15', label: 'Data retrieval optimization', state: 'run' },
];

const GpuProfiling = () => {
  return (
    <section className="teammate-section">
      <div className="teammate-container">
        <h2 className="teammate-title">Your teammate&rsquo;s favorite teammate</h2>

        <div className="teammate-grid">
          <article className="teammate-card">
            <div className="teammate-visual test-visual">
              <div className="test-screenshot">
                <div className="test-window-bar">
                  <span className="dot" />
                  <span className="dot" />
                  <span className="dot" />
                </div>
                <img src="/media/composer.png" alt="Goble agent running the test suite in the chat" />
                <span className="test-cursor" />
              </div>
              <div className="test-shot-overlay">
                <span className="test-shot-dot" />
                Running tests in the built app
              </div>
              <div className="test-timeline">
                <div className="test-timeline-head">
                  <span>Testing 3/12</span>
                  <span className="test-timeline-count">25%</span>
                </div>
                <div className="test-progress">
                  <span className="test-progress-fill" />
                </div>
                <div className="test-timeline-list">
                  {TESTING_STEPS.map((step) => (
                    <div
                      className={`test-step ${step.state === 'run' ? 'is-running' : ''}`}
                      key={step.time + step.label}
                    >
                      <span className="test-step-time">{step.time}</span>
                      <span className={`test-step-state ${step.state}`}>
                        {step.state === 'done' ? '✓' : '◌'}
                      </span>
                      <span className="test-step-label">{step.label}</span>
                    </div>
                  ))}
                </div>
              </div>
            </div>
            <div className="teammate-caption">
              <span className="teammate-chip">Agent&rsquo;s computer</span>
              <span className="teammate-caption-text">Flag enabled; mobile viewport on enterprise child org</span>
            </div>
            <h3 className="teammate-heading">Tests end to end on its own computer</h3>
            <p className="teammate-text">
              Octomus spins up its own Windows, Mac, and Linux virtual machines
              as needed to build, test in its browser, and record itself
              clicking through what it built
            </p>
          </article>

          <article className="teammate-card">
            <div className="teammate-visual model-visual">
              <img
                className="model-screenshot"
                src="/media/model-picker.png"
                alt="Goble model picker with reasoning effort and agent teamwork in the composer"
              />
            </div>
            <div className="teammate-caption">
              <span className="teammate-caption-text">
                Models, reasoning effort, and agent teamwork in the composer
              </span>
            </div>
            <h3 className="teammate-heading">Gets the best from every frontier model</h3>
            <p className="teammate-text">
              Pick the right model for every task, tune its thinking effort,
              and let agents coordinate on shared work — all from the composer
            </p>
          </article>
        </div>
      </div>
    </section>
  );
};

export default GpuProfiling;
