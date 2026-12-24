"""Compare the radius and pop-chance codecs at the particle command entry point."""

GROUP = 'water particle command options'


def cases(cmd, setup):
    particles = [
        'current_down',
        'current_down{radius:-0.25f}',
        'current_down{radius:"wide"}',
        'current_down{radius:0.75f}',
        'bubble_column_up',
        'bubble_column_up{pop_chance:1.5f}',
        'bubble_column_up{pop_chance:0.75f}',
    ]
    return [cmd(f'/particle minecraft:{particle} ~ ~1 ~ 0 0 0 0 1 force') for particle in particles]
