import './GpuProfiling.css';

const GpuProfiling = () => {
  return (
    <section className="teammate-section">
      <div className="teammate-container">
        <h2 className="teammate-title">Your teammate&rsquo;s favorite teammate</h2>

        <div className="teammate-grid">
          <article className="teammate-card">
            <div className="teammate-visual diff-visual">
              <img
                className="diff-screenshot"
                src="/media/diff-review.png"
                alt="Goble Review side panel showing a syntax-highlighted diff with green and red change bands and the changed file list"
              />
            </div>
            <div className="teammate-caption">
              <span className="teammate-caption-text">
                Syntax-coloured diffs, change bands, and staged files inline
              </span>
            </div>
            <h3 className="teammate-heading">Reviews every change inline</h3>
            <p className="teammate-text">
              See the exact diff beside the conversation — highlighted code,
              green and red change bands, and the changed files list, ready to
              commit without leaving the workspace
            </p>
          </article>

          <article className="teammate-card">
            <div className="teammate-visual model-visual">
              <img
                className="model-screenshot"
                src="/media/model-picker.png"
                alt="Goble model picker close-up with Thinking effort and Agent teamwork submenu above the Add model footer"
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
