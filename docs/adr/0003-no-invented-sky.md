# Never invent sky

Every star and trail in a Star Line image comes from light the camera recorded. We can rotate recorded stars about the celestial pole to any moment, so gaps can be closed with real frames, and we never use a generative model to paint sky.

- Short gaps, the second or two between frames, are closed automatically.
- Long gaps, from pauses, missing frames or cloud, can be bridged by rotating stars from the sequence's own frames. This is off by default, because nobody recorded that part of the trail.

This will look like a missing feature next to editors with generative fill. It is deliberate: a star-trail photo is a record of a real sky.
